//! Installs a verified release archive on this machine and restarts into it.
//!
//! Steps, each of which leaves the old version running if it fails:
//! 1. unpack into `data_dir/update/staging`, refusing anything outside `nexus/` and links;
//! 2. run the new binary: `--version` must name the expected version and `check-config` must
//!    accept this machine's nexus.toml;
//! 3. keep the running binary as `nexus.prev`, then rename the new one over it (atomic);
//! 4. swap the panel files (hub only) and `nexusctl`;
//! 5. restart by exec'ing the new binary in the same process, so systemd, Docker or anything
//!    else supervising Nexus sees no stop.
//!
//! A marker (`data_dir/update-pending.json`) lets the new version roll itself back: if it does
//! not stay up for a minute three starts in a row, `nexus.prev` is put back.

use std::{
    io::Read,
    path::{Component, Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize};

/// Largest archive or unpacked size accepted (the real ones are ~10 MB).
pub const MAX_ARCHIVE: u64 = 128 * 1024 * 1024;
const MAX_UNPACKED: u64 = 384 * 1024 * 1024;
/// Starts in a row that may fail before the old version is put back.
const MAX_ATTEMPTS: u32 = 3;
/// How long a new version must stay up to count as working.
pub const CONFIRM_AFTER: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize)]
struct Pending {
    from: String,
    to: String,
    prev: PathBuf,
    exe: PathBuf,
    #[serde(default)]
    attempts: u32,
}

/// Outcome of the last update on this machine, kept until the next one.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct LastResult {
    pub from: String,
    pub to: String,
    pub ok: bool,
    pub message: String,
    pub at: u64,
}

pub fn work_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("update")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Is this process running inside a container? Then the image, not the binary, is updated.
pub fn in_container() -> bool {
    Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists()
}

/// `amd64`, `arm64` or `armv7`, as the release archives are named.
pub fn release_arch() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Some("amd64"),
        "aarch64" => Some("arm64"),
        "arm" => Some("armv7"),
        _ => None,
    }
}

/// Why this machine can't install updates by itself, if it can't: a code for the panel and a
/// sentence for error messages.
pub fn blocker(allow_remote: bool) -> Option<(&'static str, &'static str)> {
    if !allow_remote {
        return Some((
            "off",
            "updates are turned off in nexus.toml ([update] allow_remote = false)",
        ));
    }
    if !cfg!(unix) {
        return Some(("os", "updates are only installed on Linux"));
    }
    if in_container() {
        return Some(("container", "runs in a container: pull the new image instead"));
    }
    if release_arch().is_none() {
        return Some(("arch", "there is no release build for this CPU type"));
    }
    None
}

/// Unpacks a release archive into `dest`. Only regular files and folders under `nexus/`.
pub fn unpack(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    if dest.exists() {
        std::fs::remove_dir_all(dest).with_context(|| format!("clearing {}", dest.display()))?;
    }
    std::fs::create_dir_all(dest)?;
    let file = std::fs::File::open(archive)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut total = 0u64;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let mut parts = path.components();
        ensure!(
            parts.next() == Some(Component::Normal("nexus".as_ref())),
            "unexpected file in the archive: {}",
            path.display()
        );
        ensure!(
            path.components().all(|c| matches!(c, Component::Normal(_))),
            "unsafe path in the archive: {}",
            path.display()
        );
        let out = dest.join(&path);
        match entry.header().entry_type() {
            tar::EntryType::Directory => std::fs::create_dir_all(&out)?,
            tar::EntryType::Regular => {
                total += entry.size();
                ensure!(total <= MAX_UNPACKED, "the archive unpacks to more than expected");
                if let Some(dir) = out.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                let mut f = std::fs::File::create(&out)?;
                std::io::copy(&mut (&mut entry).take(MAX_UNPACKED), &mut f)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let exec = entry.header().mode().unwrap_or(0o644) & 0o111 != 0;
                    let mode = if exec { 0o755 } else { 0o644 };
                    f.set_permissions(std::fs::Permissions::from_mode(mode))?;
                }
            }
            // Links could point anywhere on the machine.
            other => bail!("unexpected {other:?} in the archive: {}", path.display()),
        }
    }
    ensure!(dest.join("nexus/nexus").is_file(), "the archive has no nexus binary");
    Ok(())
}

/// Runs the new binary before it replaces the running one.
fn smoke_test(bin: &Path, version: &str, config: &Path) -> anyhow::Result<()> {
    let out = std::process::Command::new(bin)
        .arg("--version")
        .output()
        .context("the new version does not start on this machine")?;
    let printed = String::from_utf8_lossy(&out.stdout);
    ensure!(
        out.status.success() && printed.trim() == format!("nexus {version}"),
        "the new binary says it is \"{}\", not Nexus {version}",
        printed.trim()
    );
    let out = std::process::Command::new(bin)
        .arg("--config")
        .arg(config)
        .arg("check-config")
        .output()
        .context("running the new version")?;
    ensure!(
        out.status.success(),
        "the new version does not accept this machine's settings: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// Copies to `<dest>.new`, then renames over `dest`, so `dest` is never half-written.
fn replace_file(src: &Path, dest: &Path, mode: u32) -> anyhow::Result<()> {
    let tmp = sibling(dest, "new");
    std::fs::copy(src, &tmp).with_context(|| format!("writing {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    std::fs::rename(&tmp, dest).with_context(|| format!("replacing {}", dest.display()))?;
    Ok(())
}

/// `/usr/local/bin/nexus` → `/usr/local/bin/nexus.<ext>`.
fn sibling(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

/// Swaps a folder: new files into `<dir>.new`, then two renames.
fn replace_dir(src: &Path, dest: &Path) -> anyhow::Result<()> {
    let new = sibling(dest, "new");
    let old = sibling(dest, "old");
    for d in [&new, &old] {
        if d.exists() {
            std::fs::remove_dir_all(d)?;
        }
    }
    copy_dir(src, &new)?;
    if dest.exists() {
        std::fs::rename(dest, &old)?;
    }
    if let Err(e) = std::fs::rename(&new, dest) {
        let _ = std::fs::rename(&old, dest);
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

fn copy_dir(src: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dest.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else {
            std::fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

pub struct Target<'a> {
    pub config: &'a Path,
    pub data_dir: &'a Path,
    /// Panel folder to replace, on a hub.
    pub panel_dir: Option<&'a Path>,
}

/// Installs an unpacked, verified release. The caller restarts afterwards with [`restart`].
pub fn install(archive: &Path, version: &str, t: &Target) -> anyhow::Result<()> {
    let staging = work_dir(t.data_dir).join("staging");
    unpack(archive, &staging)?;
    let root = staging.join("nexus");
    let new_bin = root.join("nexus");
    smoke_test(&new_bin, version, t.config)?;

    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .context("finding the running binary")?;
    let prev = sibling(&exe, "prev");
    std::fs::copy(&exe, &prev).with_context(|| {
        format!(
            "keeping the old version as {} (is that folder writable?)",
            prev.display()
        )
    })?;
    write_pending(
        t.data_dir,
        &Pending {
            from: crate::VERSION.into(),
            to: version.into(),
            prev: prev.clone(),
            exe: exe.clone(),
            attempts: 0,
        },
    )?;
    if let Err(e) = replace_file(&new_bin, &exe, 0o755) {
        let _ = std::fs::remove_file(pending_path(t.data_dir));
        return Err(e);
    }

    if let Some(dir) = t.panel_dir
        && root.join("panel/index.html").is_file()
        && let Err(e) = replace_dir(&root.join("panel"), dir)
    {
        // The old panel keeps working with the new binary; say so, don't undo the update.
        tracing::warn!("could not replace the panel in {}: {e:#}", dir.display());
    }
    if let Some(ctl) = exe.parent().map(|d| d.join("nexusctl"))
        && ctl.is_file()
        && root.join("install.sh").is_file()
        && let Err(e) = replace_file(&root.join("install.sh"), &ctl, 0o755)
    {
        tracing::warn!("could not update {}: {e:#}", ctl.display());
    }
    let _ = std::fs::remove_dir_all(&staging);
    tracing::info!("installed Nexus {version}; restarting into it");
    Ok(())
}

fn pending_path(data_dir: &Path) -> PathBuf {
    data_dir.join("update-pending.json")
}

fn result_path(data_dir: &Path) -> PathBuf {
    data_dir.join("update-result.json")
}

fn write_pending(data_dir: &Path, p: &Pending) -> anyhow::Result<()> {
    crate::setup::write_private(&pending_path(data_dir), &serde_json::to_vec(p)?)
}

fn write_result(data_dir: &Path, r: &LastResult) {
    if let Ok(b) = serde_json::to_vec(r) {
        let _ = crate::setup::write_private(&result_path(data_dir), &b);
    }
}

pub fn last_result(data_dir: &Path) -> Option<LastResult> {
    serde_json::from_slice(&std::fs::read(result_path(data_dir)).ok()?).ok()
}

/// Replaces this process with `exe`, keeping its arguments. Called a moment after answering
/// the request, so the hub hears that the install worked.
pub fn restart_into(exe: &Path) -> ! {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(exe).args(&args).exec();
        tracing::error!("could not restart into {}: {err}", exe.display());
    }
    #[cfg(not(unix))]
    let _ = (exe, args);
    // A supervisor (systemd: Restart=on-failure) starts the new binary.
    std::process::exit(75)
}

pub fn restart() -> ! {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| {
            // Linux names a replaced binary "/path (deleted)"; the new one is at the path.
            let s = p.to_string_lossy();
            PathBuf::from(s.strip_suffix(" (deleted)").unwrap_or(&s).to_owned())
        })
        .unwrap_or_else(|| PathBuf::from("/proc/self/exe"));
    restart_into(&exe)
}

/// At startup, before anything else: counts starts of a freshly installed version and puts the
/// old one back if it keeps failing. Returns true when an update is waiting to be confirmed.
pub fn on_start(data_dir: &Path) -> bool {
    let path = pending_path(data_dir);
    let Ok(raw) = std::fs::read(&path) else { return false };
    let Ok(mut p) = serde_json::from_slice::<Pending>(&raw) else {
        let _ = std::fs::remove_file(&path);
        return false;
    };
    if p.to != crate::VERSION {
        // Rolled back, or replaced by hand.
        let _ = std::fs::remove_file(&path);
        return false;
    }
    p.attempts += 1;
    if p.attempts > MAX_ATTEMPTS {
        tracing::error!(
            "Nexus {} did not stay up after {MAX_ATTEMPTS} starts; going back to {}",
            p.to,
            p.from
        );
        let _ = std::fs::remove_file(&path);
        write_result(
            data_dir,
            &LastResult {
                from: p.from.clone(),
                to: p.to.clone(),
                ok: false,
                message: format!("Nexus {} kept stopping, so {} was put back", p.to, p.from),
                at: now(),
            },
        );
        if std::fs::rename(&p.prev, &p.exe).is_ok() {
            restart_into(&p.exe);
        }
        tracing::error!("could not put {} back", p.prev.display());
        return false;
    }
    let _ = write_pending(data_dir, &p);
    true
}

/// Called once the new version has stayed up for [`CONFIRM_AFTER`].
pub fn confirm(data_dir: &Path) {
    let path = pending_path(data_dir);
    let Ok(p) = std::fs::read(&path)
        .map_err(|_| ())
        .and_then(|r| serde_json::from_slice::<Pending>(&r).map_err(|_| ()))
    else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    if p.to == crate::VERSION {
        tracing::info!("updated from Nexus {} to {}", p.from, p.to);
        write_result(
            data_dir,
            &LastResult {
                from: p.from,
                to: p.to,
                ok: true,
                message: String::new(),
                at: now(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(entries: &[(&str, &[u8], tar::EntryType)]) -> tempfile_lite::TempDir {
        let dir = tempfile_lite::TempDir::new();
        let f = std::fs::File::create(dir.path().join("a.tar.gz")).unwrap();
        let mut b = tar::Builder::new(flate2::write::GzEncoder::new(f, flate2::Compression::fast()));
        for (name, data, kind) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(*kind);
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            if *kind == tar::EntryType::Symlink {
                h.set_link_name("/etc/passwd").unwrap();
            }
            // set_path refuses "..", so write the name bytes directly like a hostile archive would.
            let bytes = name.as_bytes();
            h.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
            h.set_cksum();
            b.append(&h, *data).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
        dir
    }

    #[test]
    fn unpacks_a_release() {
        let d = archive(&[
            ("nexus/", b"", tar::EntryType::Directory),
            ("nexus/nexus", b"#!/bin/sh\n", tar::EntryType::Regular),
            ("nexus/panel/index.html", b"<html>", tar::EntryType::Regular),
        ]);
        let out = d.path().join("out");
        unpack(&d.path().join("a.tar.gz"), &out).unwrap();
        assert!(out.join("nexus/panel/index.html").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(out.join("nexus/nexus")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[test]
    fn refuses_hostile_archives() {
        for bad in [
            vec![("nexus/../../evil", &b"x"[..], tar::EntryType::Regular)],
            vec![("/etc/evil", &b"x"[..], tar::EntryType::Regular)],
            vec![("other/nexus", &b"x"[..], tar::EntryType::Regular)],
            vec![("nexus/nexus", &b""[..], tar::EntryType::Symlink)],
            vec![("nexus/panel/x", &b"x"[..], tar::EntryType::Regular)],
        ] {
            let d = archive(&bad);
            let out = d.path().join("out");
            assert!(unpack(&d.path().join("a.tar.gz"), &out).is_err(), "{:?}", bad[0].0);
            assert!(!d.path().join("evil").exists());
        }
    }

    #[test]
    fn rolls_back_after_failed_starts() {
        let d = tempfile_lite::TempDir::new();
        let exe = d.path().join("nexus");
        let prev = d.path().join("nexus.prev");
        std::fs::write(&prev, b"old").unwrap();
        let p = Pending {
            from: "1.0.0".into(),
            to: "0.0.0-other".into(),
            prev: prev.clone(),
            exe: exe.clone(),
            attempts: 0,
        };
        // A marker for another version is stale and dropped.
        write_pending(d.path(), &p).unwrap();
        assert!(!on_start(d.path()));
        assert!(!pending_path(d.path()).exists());

        let p = Pending {
            to: crate::VERSION.into(),
            ..p
        };
        write_pending(d.path(), &p).unwrap();
        for _ in 0..MAX_ATTEMPTS {
            assert!(on_start(d.path()));
        }
        confirm(d.path());
        assert!(!pending_path(d.path()).exists());
        let r = last_result(d.path()).unwrap();
        assert!(r.ok && r.to == crate::VERSION);
    }
}

/// A tiny temp-dir helper for the tests, so no crate is added for it.
#[cfg(test)]
mod tempfile_lite {
    pub struct TempDir(std::path::PathBuf);
    impl TempDir {
        pub fn new() -> Self {
            let p = std::env::temp_dir().join(format!("nexus-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
