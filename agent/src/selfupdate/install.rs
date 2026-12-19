//! Installs a verified release archive on this machine and restarts into it.
//!
//! Prepares the signed package before publishing it. The private pending marker records the
//! companion swaps before activation. The binary is installed last and restored last, so startup
//! can finish recovery before it opens a listener. Older markers only cover the binary.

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
    #[serde(default)]
    companions: Vec<Companion>,
}

#[derive(Serialize, Deserialize)]
struct Companion {
    dest: PathBuf,
    work: PathBuf,
    had_original: bool,
}

impl Companion {
    fn prepare(src: &Path, dest: &Path) -> anyhow::Result<Self> {
        let kind = std::fs::symlink_metadata(src)?.file_type();
        let had_original = match std::fs::symlink_metadata(dest) {
            Ok(m) => {
                ensure!(
                    (kind.is_dir() && m.is_dir()) || (kind.is_file() && m.is_file()),
                    "unexpected file type at {}",
                    dest.display()
                );
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        };
        let work = sibling(dest, &format!("update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&work)?;
        let this = Self {
            dest: dest.into(),
            work,
            had_original,
        };
        let new = this.work.join("new");
        let copy = if kind.is_dir() {
            copy_dir(src, &new)
        } else {
            replace_file(src, &new, 0o755)
        };
        if let Err(e) = copy {
            this.cleanup();
            return Err(e);
        }
        Ok(this)
    }

    fn activate(&self) -> anyhow::Result<()> {
        if self.had_original {
            std::fs::rename(&self.dest, self.work.join("old"))?;
        }
        std::fs::rename(self.work.join("new"), &self.dest)?;
        Ok(())
    }

    fn restore(&self) -> anyhow::Result<()> {
        let old = self.work.join("old");
        if self.had_original {
            // No backup means either activation never reached this path or it was already undone.
            if old.try_exists()? {
                remove_entry(&self.dest)?;
                std::fs::rename(old, &self.dest)?;
            }
        } else if !self.work.join("new").try_exists()? {
            remove_entry(&self.dest)?;
        }
        Ok(())
    }

    fn cleanup(&self) {
        if let Err(e) = std::fs::remove_dir_all(&self.work)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("could not clean up {}: {e}", self.work.display());
        }
    }
}

fn remove_entry(path: &Path) -> anyhow::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path)?,
        Ok(_) => std::fs::remove_file(path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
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

/// Writes to a fresh sibling, then renames over the destination.
fn replace_file(src: &Path, dest: &Path, mode: u32) -> anyhow::Result<()> {
    let tmp = sibling(dest, &format!("new-{}", uuid::Uuid::new_v4()));
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        std::io::copy(&mut std::fs::File::open(src)?, &mut output)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        output.sync_all()?;
        std::fs::rename(&tmp, dest).with_context(|| format!("replacing {}", dest.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

/// `/usr/local/bin/nexus` → `/usr/local/bin/nexus.<ext>`.
fn sibling(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

fn copy_dir(src: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dest.join(e.file_name());
        let kind = e.file_type()?;
        if kind.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), &to)?;
        } else {
            bail!("unexpected entry in staged package: {}", e.path().display());
        }
    }
    Ok(())
}

pub struct Target<'a> {
    pub config: &'a Path,
    pub data_dir: &'a Path,
    /// Panel folder to replace, on a hub.
    pub panel_dir: Option<&'a Path>,
    pub distribution: Option<(&'a Path, &'a Path)>, // prepared release folder and live path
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
    ensure!(!pending_path(t.data_dir).try_exists()?, "an update is still pending");
    let mut sources = Vec::new();
    if let Some(dir) = t.panel_dir {
        let panel = root.join("panel");
        ensure!(panel.join("index.html").is_file(), "the archive has no panel");
        sources.push((panel, absolute_target(dir)?));
    }
    if let Some((prepared, live)) = t.distribution {
        sources.push((prepared.to_owned(), absolute_target(live)?));
    }
    let ctl = exe.with_file_name("nexusctl");
    if ctl.try_exists()? {
        let script = root.join("install.sh");
        ensure!(script.is_file(), "the archive has no installer");
        sources.push((script, ctl));
    }
    let data = t.data_dir.canonicalize()?;
    for (i, (_, dest)) in sources.iter().enumerate() {
        ensure!(
            !paths_overlap(dest, &data)
                && !paths_overlap(dest, &exe)
                && sources[..i].iter().all(|(_, other)| !paths_overlap(dest, other)),
            "update destinations overlap at {}",
            dest.display()
        );
    }

    let mut p = Pending {
        from: crate::VERSION.into(),
        to: version.into(),
        prev: sibling(&exe, "prev"),
        exe,
        attempts: 0,
        companions: Vec::new(),
    };
    let prepare = (|| {
        for (src, dest) in sources {
            p.companions.push(Companion::prepare(&src, &dest)?);
        }
        replace_file(&p.exe, &p.prev, 0o755).context("keeping the old Nexus binary")?;
        write_pending(t.data_dir, &p)
    })();
    if let Err(e) = prepare {
        cleanup_companions(&p);
        return Err(e);
    }

    if let Err(e) = activate(&p, &new_bin) {
        if let Err(recovery) = restore_companions(&p).and_then(|()| clear_pending(t.data_dir, &p)) {
            tracing::error!("update failed: {e:#}; recovery will continue at startup: {recovery:#}");
            // Do not keep serving a partially installed release.
            std::process::exit(75);
        }
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&staging);
    tracing::info!("installed Nexus {version}; restarting into it");
    Ok(())
}

fn absolute_target(path: &Path) -> anyhow::Result<PathBuf> {
    let name = path.file_name().context("missing update destination name")?;
    let parent = path.parent().context("missing update destination parent")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    Ok(parent.canonicalize()?.join(name))
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

fn activate(p: &Pending, new_bin: &Path) -> anyhow::Result<()> {
    for entry in &p.companions {
        entry
            .activate()
            .with_context(|| format!("activating {}", entry.dest.display()))?;
    }
    replace_file(new_bin, &p.exe, 0o755)
}

fn restore_companions(p: &Pending) -> anyhow::Result<()> {
    for entry in p.companions.iter().rev() {
        entry
            .restore()
            .with_context(|| format!("restoring {}", entry.dest.display()))?;
    }
    Ok(())
}

fn cleanup_companions(p: &Pending) {
    for entry in &p.companions {
        entry.cleanup();
    }
}

fn clear_pending(data_dir: &Path, p: &Pending) -> anyhow::Result<()> {
    std::fs::remove_file(pending_path(data_dir))?;
    cleanup_companions(p);
    Ok(())
}

pub fn update_pending(data_dir: &Path) -> bool {
    pending_path(data_dir).try_exists().unwrap_or(true)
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
pub fn on_start(data_dir: &Path) -> anyhow::Result<bool> {
    let path = pending_path(data_dir);
    let raw = match std::fs::read(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let mut p: Pending = serde_json::from_slice(&raw).context("reading the interrupted update marker")?;
    if p.to != crate::VERSION {
        // An older binary may start if the process stopped before the last rename, or immediately
        // after a completed binary rollback. Recovery can run again before serving requests.
        if p.from == crate::VERSION {
            restore_companions(&p)?;
        }
        clear_pending(data_dir, &p)?;
        return Ok(false);
    }
    p.attempts = p.attempts.saturating_add(1);
    if p.attempts > MAX_ATTEMPTS {
        tracing::error!(
            "Nexus {} did not stay up after {MAX_ATTEMPTS} starts; going back to {}",
            p.to,
            p.from
        );
        rollback(data_dir, &p)?;
        restart_into(&p.exe);
    }
    write_pending(data_dir, &p)?;
    Ok(true)
}

fn rollback(data_dir: &Path, p: &Pending) -> anyhow::Result<()> {
    restore_companions(p)?;
    // Keep the old binary intact if recovery is interrupted. Remove the journal only after the
    // old executable has been restored; its startup can finish cleanup if this process stops.
    replace_file(&p.prev, &p.exe, 0o755).context("restoring the previous Nexus binary")?;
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
    clear_pending(data_dir, p)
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
    if p.to == crate::VERSION {
        if let Err(e) = clear_pending(data_dir, &p) {
            tracing::warn!("could not confirm the update: {e:#}");
            return;
        }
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
    fn restores_binary_panel_distribution_and_cli() {
        let d = tempfile_lite::TempDir::new();
        let data = d.path().join("data");
        let exe = d.path().join("nexus");
        let prev = d.path().join("nexus.prev");
        let new_bin = d.path().join("candidate");
        std::fs::write(&exe, b"old binary").unwrap();
        std::fs::write(&prev, b"old binary").unwrap();
        std::fs::write(&new_bin, b"new binary").unwrap();
        let mut companions = Vec::new();
        for (dir, file) in [("panel", "index.html"), ("dist", "SHA256SUMS")] {
            let live = d.path().join(dir);
            let staged = sibling(&live, "fixture");
            for (p, bytes) in [(&live, b"old contents"), (&staged, b"new contents")] {
                std::fs::create_dir(p).unwrap();
                std::fs::write(p.join(file), bytes).unwrap();
            }
            companions.push(Companion::prepare(&staged, &live).unwrap());
        }
        let ctl = d.path().join("nexusctl");
        let new_ctl = sibling(&ctl, "fixture");
        std::fs::write(&ctl, b"old cli").unwrap();
        std::fs::write(&new_ctl, b"new cli").unwrap();
        companions.push(Companion::prepare(&new_ctl, &ctl).unwrap());

        let p = Pending {
            from: "1.0.0-alpha.1".into(),
            to: crate::VERSION.into(),
            prev,
            exe: exe.clone(),
            attempts: MAX_ATTEMPTS,
            companions,
        };
        write_pending(&data, &p).unwrap();
        activate(&p, &new_bin).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new binary");
        assert_eq!(
            std::fs::read(d.path().join("dist/SHA256SUMS")).unwrap(),
            b"new contents"
        );

        rollback(&data, &p).unwrap();
        assert_eq!(std::fs::read(exe).unwrap(), b"old binary");
        assert_eq!(std::fs::read(ctl).unwrap(), b"old cli");
        for file in ["panel/index.html", "dist/SHA256SUMS"] {
            assert_eq!(std::fs::read(d.path().join(file)).unwrap(), b"old contents");
        }
        assert!(!update_pending(&data));
        assert!(p.companions.iter().all(|c| !c.work.exists()));
        assert!(!last_result(&data).unwrap().ok);
    }

    #[test]
    fn recovers_interrupted_directory_swap_before_binary_change() {
        let d = tempfile_lite::TempDir::new();
        let old = d.path().join("live");
        let new = d.path().join("fixture");
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        std::fs::write(old.join("old.txt"), b"keep").unwrap();
        let just_created = d.path().join("not-yet-present");
        let p = Pending {
            from: crate::VERSION.into(),
            to: "99.0.0".into(),
            prev: d.path().join("prev"),
            exe: d.path().join("nexus"),
            attempts: 0,
            companions: vec![
                Companion::prepare(&new, &just_created).unwrap(),
                Companion::prepare(&new, &old).unwrap(),
            ],
        };
        write_pending(d.path(), &p).unwrap();
        p.companions[0].activate().unwrap();
        std::fs::rename(&old, p.companions[1].work.join("old")).unwrap();

        // Run recovery twice, including a stop after companions were already restored.
        restore_companions(&p).unwrap();
        assert!(!on_start(d.path()).unwrap());
        assert_eq!(std::fs::read(old.join("old.txt")).unwrap(), b"keep");
        assert!(!just_created.exists());
        assert!(!update_pending(d.path()));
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
            companions: Vec::new(),
        };
        // A marker for another version is stale and dropped.
        write_pending(d.path(), &p).unwrap();
        assert!(!on_start(d.path()).unwrap());
        assert!(!pending_path(d.path()).exists());

        let p = Pending {
            to: crate::VERSION.into(),
            ..p
        };
        write_pending(d.path(), &p).unwrap();
        for _ in 0..MAX_ATTEMPTS {
            assert!(on_start(d.path()).unwrap());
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
