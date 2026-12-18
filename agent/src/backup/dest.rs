//! Talking to where archives are kept: a local folder, an SMB or NFS share mounted for the
//! duration of one run, or an SFTP server.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, anyhow, bail};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh_sftp::{client::SftpSession, protocol::OpenFlags};
use tokio::io::AsyncWriteExt;

use super::model::{Archive, Destination, archive_time};
use crate::manage::JobLog;

pub enum Session {
    Dir {
        base: PathBuf,
        /// Mount point to unmount when done.
        mount: Option<PathBuf>,
    },
    Sftp {
        sftp: SftpSession,
        base: String,
        _ssh: russh::client::Handle<SshClient>,
    },
}

/// Opens the destination. Returns the session and, for SFTP, the server's host key
/// fingerprint (to pin it on first contact).
pub async fn open(dest: &Destination, scratch: &Path, log: &JobLog) -> anyhow::Result<(Session, Option<String>)> {
    match dest {
        Destination::Local { path } => {
            let base = PathBuf::from(path);
            tokio::fs::create_dir_all(&base)
                .await
                .with_context(|| format!("cannot create {}", base.display()))?;
            Ok((Session::Dir { base, mount: None }, None))
        }
        Destination::Smb {
            host,
            share,
            path,
            username,
            password,
            domain,
            version,
        } => {
            let mp = mount_point(scratch).await?;
            // Credentials go in a file only Nexus can read, never on the command line.
            let creds = scratch.join(format!("{}.cred", mp.file_name().unwrap().to_string_lossy()));
            let mut body = String::new();
            if username.is_empty() {
                body.push_str("username=guest\npassword=\n");
            } else {
                body.push_str(&format!("username={username}\npassword={password}\n"));
            }
            if !domain.is_empty() {
                body.push_str(&format!("domain={domain}\n"));
            }
            crate::manage::write_private(&creds, body.as_bytes()).await?;
            let opts = format!(
                "credentials={},vers={version},iocharset=utf8,noserverino",
                creds.display()
            );
            log.line(format!("Mounting //{host}/{share}"));
            let res = mount(&["-t", "cifs", &format!("//{host}/{share}"), &path_str(&mp), "-o", &opts]).await;
            let _ = tokio::fs::remove_file(&creds).await;
            if let Err(e) = res {
                let _ = tokio::fs::remove_dir(&mp).await;
                return Err(e);
            }
            dir_session(mp, path).await
        }
        Destination::Nfs {
            host,
            export,
            path,
            options,
        } => {
            let mp = mount_point(scratch).await?;
            log.line(format!("Mounting {host}:{export}"));
            let src = format!("{host}:{export}");
            let mp_s = path_str(&mp);
            let mut args = vec!["-t", "nfs", src.as_str(), mp_s.as_str()];
            if !options.is_empty() {
                args.extend(["-o", options.as_str()]);
            }
            if let Err(e) = mount(&args).await {
                let _ = tokio::fs::remove_dir(&mp).await;
                return Err(e);
            }
            dir_session(mp, path).await
        }
        Destination::Sftp {
            host,
            port,
            username,
            password,
            private_key,
            path,
            host_key,
        } => {
            log.line(format!("Connecting to {host}:{port} (SFTP)"));
            let seen = Arc::new(Mutex::new(None));
            let handler = SshClient {
                expect: host_key.clone(),
                seen: seen.clone(),
            };
            let config = Arc::new(russh::client::Config {
                inactivity_timeout: Some(Duration::from_secs(120)),
                ..Default::default()
            });
            let connect = russh::client::connect(config, (host.as_str(), *port), handler);
            let res = tokio::time::timeout(Duration::from_secs(20), connect).await;
            let fp = seen.lock().unwrap().clone();
            let mut ssh = match res {
                Err(_) => bail!("{host}:{port} did not answer within 20 s"),
                Ok(Err(e)) => {
                    if let Some(fp) = &fp
                        && !host_key.is_empty()
                        && fp != host_key
                    {
                        bail!(
                            "the server's host key changed (now {fp}, expected {host_key}). If you \
                             replaced the server on purpose, edit the plan and clear the host key."
                        );
                    }
                    return Err(anyhow!("cannot connect to {host}:{port}: {e}"));
                }
                Ok(Ok(s)) => s,
            };
            let ok = if !private_key.trim().is_empty() {
                let key = russh::keys::decode_secret_key(private_key.trim(), None)
                    .map_err(|e| anyhow!("the private key cannot be read: {e}"))?;
                let hash = ssh.best_supported_rsa_hash().await.ok().flatten().flatten();
                ssh.authenticate_publickey(username, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                    .await?
                    .success()
            } else {
                ssh.authenticate_password(username, password).await?.success()
            };
            if !ok {
                bail!("the SSH server refused user {username} (wrong password or key)");
            }
            let channel = ssh.channel_open_session().await?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .context("the server does not offer SFTP")?;
            let sftp = SftpSession::new(channel.into_stream())
                .await
                .map_err(|e| anyhow!("SFTP failed to start: {e}"))?;
            sftp.set_timeout(60);
            let base = if path.is_empty() { ".".to_string() } else { path.clone() };
            sftp_mkdirs(&sftp, &base).await?;
            Ok((Session::Sftp { sftp, base, _ssh: ssh }, fp))
        }
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

async fn mount_point(scratch: &Path) -> anyhow::Result<PathBuf> {
    let mut b = [0u8; 6];
    rand::fill(&mut b);
    let mp = scratch.join(format!("mnt-{}", hex::encode(b)));
    tokio::fs::create_dir_all(&mp).await?;
    Ok(mp)
}

async fn dir_session(mp: PathBuf, sub: &str) -> anyhow::Result<(Session, Option<String>)> {
    let base = if sub.is_empty() { mp.clone() } else { mp.join(sub) };
    if let Err(e) = tokio::fs::create_dir_all(&base).await {
        unmount(&mp).await;
        bail!("cannot create {sub} on the share: {e}");
    }
    Ok((Session::Dir { base, mount: Some(mp) }, None))
}

async fn mount(args: &[&str]) -> anyhow::Result<()> {
    let out = tokio::time::timeout(
        Duration::from_secs(60),
        tokio::process::Command::new("mount").args(args).output(),
    )
    .await
    .map_err(|_| anyhow!("mounting the share timed out"))?;
    let out = match out {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            bail!("the mount command is missing on this machine")
        }
        Err(e) => return Err(e.into()),
    };
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let hint =
        if err.contains("only root") || err.contains("must be superuser") || err.contains("Operation not permitted") {
            " Mounting needs Nexus to run as root (in Docker: cap_add SYS_ADMIN). Or mount the share \
         on the machine yourself and pick \"Folder\"."
        } else if err.contains("wrong fs type") || err.contains("unknown filesystem") || err.contains("helper program")
        {
            " Install cifs-utils (SMB) or nfs-common (NFS) on the machine."
        } else if err.contains("Permission denied") || err.contains("error(13)") {
            " Check the user name and password, and that the user may write to the share."
        } else {
            ""
        };
    bail!("mount failed: {}.{hint}", err.trim_end_matches('.'))
}

async fn unmount(mp: &Path) {
    let ok = tokio::process::Command::new("umount")
        .arg(mp)
        .output()
        .await
        .is_ok_and(|o| o.status.success());
    if !ok {
        // Busy for a moment after a large copy; a lazy unmount finishes on its own.
        let _ = tokio::process::Command::new("umount").arg("-l").arg(mp).output().await;
    }
    let _ = tokio::fs::remove_dir(mp).await;
}

async fn sftp_mkdirs(sftp: &SftpSession, path: &str) -> anyhow::Result<()> {
    if path == "." || sftp.try_exists(path).await.unwrap_or(false) {
        return Ok(());
    }
    let mut cur = if path.starts_with('/') {
        String::from("/")
    } else {
        String::new()
    };
    for part in path.split('/').filter(|p| !p.is_empty()) {
        if !cur.is_empty() && !cur.ends_with('/') {
            cur.push('/');
        }
        cur.push_str(part);
        if !sftp.try_exists(cur.as_str()).await.unwrap_or(false) {
            sftp.create_dir(cur.as_str())
                .await
                .map_err(|e| anyhow!("cannot create {cur} on the server: {e}"))?;
        }
    }
    Ok(())
}

impl Session {
    fn sftp_path(base: &str, name: &str) -> String {
        if base == "." {
            name.to_string()
        } else {
            format!("{base}/{name}")
        }
    }

    /// Copies a local file to the destination as `name`, through a temporary name so a broken
    /// upload never looks like a finished archive.
    pub async fn put(&self, local: &Path, name: &str) -> anyhow::Result<()> {
        let part = format!(".{name}.part");
        match self {
            Session::Dir { base, .. } => {
                let tmp = base.join(&part);
                let res = async {
                    if tokio::fs::rename(local, &tmp).await.is_err() {
                        tokio::fs::copy(local, &tmp).await?;
                        let f = tokio::fs::File::open(&tmp).await?;
                        f.sync_all().await?;
                    }
                    tokio::fs::rename(&tmp, base.join(name)).await?;
                    anyhow::Ok(())
                }
                .await;
                if res.is_err() {
                    let _ = tokio::fs::remove_file(&tmp).await;
                }
                res.with_context(|| format!("cannot write to {}", base.display()))
            }
            Session::Sftp { sftp, base, .. } => {
                let tmp = Self::sftp_path(base, &part);
                let res = async {
                    let mut src = tokio::fs::File::open(local).await?;
                    let mut dst = sftp
                        .open_with_flags(tmp.as_str(), OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE)
                        .await?;
                    tokio::io::copy(&mut src, &mut dst).await?;
                    dst.shutdown().await?;
                    let fin = Self::sftp_path(base, name);
                    let _ = sftp.remove_file(fin.as_str()).await;
                    sftp.rename(tmp.as_str(), fin.as_str()).await?;
                    anyhow::Ok(())
                }
                .await;
                if res.is_err() {
                    let _ = sftp.remove_file(tmp.as_str()).await;
                }
                res.context("upload failed")
            }
        }
    }

    pub async fn get(&self, name: &str, local: &Path) -> anyhow::Result<()> {
        match self {
            Session::Dir { base, .. } => {
                tokio::fs::copy(base.join(name), local)
                    .await
                    .with_context(|| format!("cannot read {name}"))?;
            }
            Session::Sftp { sftp, base, .. } => {
                let mut src = sftp
                    .open(Self::sftp_path(base, name))
                    .await
                    .map_err(|e| anyhow!("cannot open {name} on the server: {e}"))?;
                let mut dst = tokio::fs::File::create(local).await?;
                tokio::io::copy(&mut src, &mut dst).await?;
                dst.sync_all().await?;
            }
        }
        Ok(())
    }

    /// Archives whose names start with `prefix`, newest first.
    pub async fn list(&self, prefix: &str) -> anyhow::Result<Vec<Archive>> {
        let mut out = Vec::new();
        match self {
            Session::Dir { base, .. } => {
                let mut rd = tokio::fs::read_dir(base).await?;
                while let Some(e) = rd.next_entry().await? {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if let Some(time) = archive_time(prefix, &name) {
                        let size = e.metadata().await.map(|m| m.len()).unwrap_or(0);
                        out.push(Archive { name, size, time });
                    }
                }
            }
            Session::Sftp { sftp, base, .. } => {
                for e in sftp.read_dir(base.as_str()).await.map_err(|e| anyhow!("{e}"))? {
                    let name = e.file_name();
                    if let Some(time) = archive_time(prefix, &name) {
                        let size = e.metadata().size.unwrap_or(0);
                        out.push(Archive { name, size, time });
                    }
                }
            }
        }
        out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.name.cmp(&a.name)));
        Ok(out)
    }

    pub async fn delete(&self, name: &str) -> anyhow::Result<()> {
        match self {
            Session::Dir { base, .. } => tokio::fs::remove_file(base.join(name)).await?,
            Session::Sftp { sftp, base, .. } => sftp
                .remove_file(Self::sftp_path(base, name))
                .await
                .map_err(|e| anyhow!("{e}"))?,
        }
        Ok(())
    }

    /// Free space at the destination, where it can be told.
    pub async fn free_space(&self) -> Option<u64> {
        match self {
            Session::Dir { base, .. } => {
                let out = tokio::process::Command::new("df")
                    .args(["-Pk"])
                    .arg(base)
                    .output()
                    .await
                    .ok()?;
                let text = String::from_utf8_lossy(&out.stdout);
                let kb: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
                Some(kb * 1024)
            }
            Session::Sftp { sftp, base, .. } => {
                let st = sftp.fs_info(base.as_str()).await.ok()??;
                Some(st.blocks_avail * st.fragment_size)
            }
        }
    }

    pub async fn close(self) {
        match self {
            Session::Dir { mount: Some(mp), .. } => unmount(&mp).await,
            Session::Dir { .. } => {}
            Session::Sftp { sftp, .. } => {
                let _ = sftp.close().await;
            }
        }
    }
}

pub struct SshClient {
    expect: String,
    seen: Arc<Mutex<Option<String>>>,
}

impl russh::client::Handler for SshClient {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fp = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.fingerprint(HashAlg::Sha256),
            PublicKeyOrCertificate::Certificate(c) => c.public_key().fingerprint(HashAlg::Sha256),
        }
        .to_string();
        let ok = self.expect.is_empty() || self.expect == fp;
        *self.seen.lock().unwrap() = Some(fp);
        Ok(ok)
    }
}
