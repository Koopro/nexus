//! Hub-only fleet update holds. Separate from nexus.toml so older binaries can still
//! read their configuration after a rollback. When the file is damaged, fail closed.

use std::{collections::BTreeSet, fs::File, io::Read, path::Path};

const FILE: &str = "update-holds.json";
const MAX_FILE: u64 = 128 * 1024;
const MAX_HOLDS: usize = 512;

#[derive(Clone, Debug)]
pub(super) enum Holds {
    Ready(BTreeSet<String>),
    Unavailable,
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 240
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Holds {
    pub(super) fn load(data_dir: &Path) -> Self {
        match Self::read(data_dir) {
            Ok(ids) => Self::Ready(ids),
            Err(error) => {
                tracing::warn!(%error, "fleet updates disabled: could not read update holds");
                Self::Unavailable
            }
        }
    }

    fn read(data_dir: &Path) -> anyhow::Result<BTreeSet<String>> {
        let file = match File::open(data_dir.join(FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
            Err(error) => return Err(error.into()),
        };
        anyhow::ensure!(file.metadata()?.is_file(), "not a regular update hold file");
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() as u64 <= MAX_FILE, "update hold file too large");
        let ids = serde_json::from_slice::<BTreeSet<String>>(&bytes)?;
        anyhow::ensure!(ids.len() <= MAX_HOLDS, "too many update holds");
        anyhow::ensure!(ids.iter().all(|id| valid_id(id)), "invalid update hold ID");
        Ok(ids)
    }

    pub(super) fn set(&mut self, data_dir: &Path, id: &str, hold: bool) -> crate::error::AppResult<()> {
        let Self::Ready(ids) = self else {
            return Err(crate::error::AppError::unavailable(
                "update hold settings could not be loaded",
            ));
        };
        if ids.contains(id) == hold {
            return Ok(());
        }
        let mut next = ids.clone();
        if hold {
            if next.len() >= MAX_HOLDS {
                return Err(crate::error::AppError::bad_request("too many update holds"));
            }
            next.insert(id.to_owned());
        } else {
            next.remove(id);
        }
        crate::setup::write_private(
            &data_dir.join(FILE),
            &serde_json::to_vec(&next).map_err(anyhow::Error::from)?,
        )?;
        *ids = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("nexus-holds-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn exact_ids_persist_privately_and_clear_without_affecting_other_nodes() {
        let dir = Dir::new();
        let mut holds = Holds::load(&dir.0);
        holds.set(&dir.0, "pi", true).unwrap();
        holds.set(&dir.0, "pi-2", true).unwrap();
        holds.set(&dir.0, "pi", false).unwrap();
        assert!(matches!(Holds::load(&dir.0), Holds::Ready(ids) if ids == BTreeSet::from(["pi-2".into()])));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(dir.0.join(FILE)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn corruption_and_oversize_never_become_an_empty_allowlist() {
        let dir = Dir::new();
        for bytes in [
            b"not-json".to_vec(),
            b"[\"../pi\"]".to_vec(),
            vec![b' '; MAX_FILE as usize + 1],
        ] {
            fs::write(dir.0.join(FILE), bytes).unwrap();
            assert!(matches!(Holds::load(&dir.0), Holds::Unavailable));
        }
    }
}
