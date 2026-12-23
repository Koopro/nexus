//! Reads a stack's compose file from a Git repository over https. Nothing is checked out and
//! nothing from the repository runs: a bare, shallow fetch without file contents into a
//! temporary folder, then the two files that are needed. What was read only fills the editor;
//! saving and deploying stay the person's decision.

use std::{path::Path, process::Stdio, time::Duration};

use axum::{Json, extract::State};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::process::Command;

use super::{compose::tempdir, manage, stacks};
use crate::{
    AppState,
    error::{AppError, AppResult},
    monitor::notify::MASK,
};

const MAX_FILE: u64 = 512 * 1024;
const NAMES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
];

/// Where a stack comes from. Kept in its `stack.json` (0600).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Source {
    pub url: String,
    /// Branch or tag; empty means the default branch.
    pub branch: String,
    /// The compose file inside the repository; empty looks for the usual names.
    pub path: String,
    /// Access token for a private repository.
    pub token: String,
    /// The commit and the hash of the compose file last taken from it.
    pub commit: String,
    pub hash: String,
}

impl Source {
    pub fn validate(&mut self) -> Result<(), String> {
        for s in [&mut self.url, &mut self.branch, &mut self.path, &mut self.token] {
            *s = s.trim().to_owned();
        }
        let ok = reqwest::Url::parse(&self.url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none()
                && u.path().len() > 1
        });
        if !ok || self.url.len() > 300 {
            return Err("Use the https:// address of the repository, without a password in it.".into());
        }
        let plain = |s: &str| {
            s.len() <= 200
                && !s.starts_with(['-', '/', '.'])
                && !s.contains("..")
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '+'))
        };
        if !plain(&self.branch) {
            return Err("That is not a valid branch name.".into());
        }
        if !plain(&self.path) {
            return Err(
                "The path of the compose file starts at the top of the repository, like apps/web/compose.yaml.".into(),
            );
        }
        if self.token.len() > 500 || self.token.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("That is not a valid token.".into());
        }
        Ok(())
    }

    /// Puts the stored token back where the panel sent [`MASK`], only for the same address.
    pub fn keep_token(&mut self, old: Option<&Source>) -> Result<(), String> {
        if self.token == MASK {
            match old.filter(|o| o.url == self.url) {
                Some(o) => self.token.clone_from(&o.token),
                None => return Err("Enter the token again for the new address.".into()),
            }
        }
        self.validate()
    }

    pub fn view(&self, compose: &str) -> Value {
        json!({ "url": self.url, "branch": self.branch, "path": self.path, "commit": self.commit,
                "hash": self.hash, "token": if self.token.is_empty() { "" } else { MASK },
                "edited": !self.hash.is_empty() && hash(compose) != self.hash })
    }
}

/// Line endings and trailing blank lines are no edit.
fn hash(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    hex::encode(Sha256::digest(text.trim_end().as_bytes()))
}

struct Git<'a> {
    dir: &'a Path,
    token: &'a str,
}

impl Git<'_> {
    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let mut c = Command::new("git");
        c.arg("-C").arg(self.dir).args(args);
        c.stdin(Stdio::null()).kill_on_drop(true);
        // Nobody else's settings, helpers or prompts, and no protocol but https.
        c.env("LC_ALL", "C")
            .env("HOME", self.dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "true")
            .env("GIT_ALLOW_PROTOCOL", "https");
        let mut config = vec![
            // A redirect could carry the token to another host.
            ("http.followRedirects", "false".to_owned()),
            ("core.hooksPath", "/dev/null".to_owned()),
            ("gc.auto", "0".to_owned()),
        ];
        if !self.token.is_empty() {
            // Through the environment: arguments are visible to every user of the machine.
            let basic = base64::engine::general_purpose::STANDARD.encode(format!("git:{}", self.token));
            config.push(("http.extraHeader", format!("Authorization: Basic {basic}")));
        }
        c.env("GIT_CONFIG_COUNT", config.len().to_string());
        for (i, (k, v)) in config.iter().enumerate() {
            c.env(format!("GIT_CONFIG_KEY_{i}"), k)
                .env(format!("GIT_CONFIG_VALUE_{i}"), v);
        }
        let out = tokio::time::timeout(Duration::from_secs(60), c.output())
            .await
            .map_err(|_| "The repository did not answer in time.".to_owned())?
            .map_err(|_| "git is not installed on this machine. Install the git package and try again.".to_owned())?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err
            .lines()
            .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
            .unwrap_or(err.trim());
        Err(first.chars().take(300).collect())
    }

    async fn file(&self, path: &str) -> Result<Option<String>, String> {
        let object = format!("FETCH_HEAD:{path}");
        // Lists without fetching; an empty answer means there is no such file.
        let entry = self.run(&["ls-tree", "FETCH_HEAD", "--", path]).await?;
        if !entry.starts_with(b"100") {
            return Ok(None);
        }
        let size = self.run(&["cat-file", "-s", &object]).await?;
        let size: u64 = String::from_utf8_lossy(&size).trim().parse().unwrap_or(u64::MAX);
        if size > MAX_FILE {
            return Err(format!("{path} is too big"));
        }
        let bytes = self.run(&["cat-file", "blob", &object]).await?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| format!("{path} is not a text file"))
    }
}

pub struct Fetched {
    compose: String,
    env: String,
    path: String,
    commit: String,
}

pub async fn fetch(s: &Source) -> Result<Fetched, String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let git = Git {
        dir: &dir.0,
        token: &s.token,
    };
    git.run(&["init", "--quiet", "--bare", "."]).await?;
    git.run(&["remote", "add", "origin", &s.url]).await?;
    let wanted = if s.branch.is_empty() { "HEAD" } else { s.branch.as_str() };
    let args = [
        "fetch",
        "--quiet",
        "--depth=1",
        "--no-tags",
        "--filter=blob:none",
        "origin",
        wanted,
    ];
    git.run(&args).await.map_err(|e| {
        if e.contains("could not read Username") || e.contains("Authentication failed") || e.contains("not found") {
            "The repository was not found, or it is private and needs a token.".to_owned()
        } else if e.contains("redirect") {
            "The address leads to another one. Copy the clone address from the website, it often ends in .git."
                .to_owned()
        } else if e.contains("find remote ref") {
            format!("There is no branch or tag named {wanted}.")
        } else {
            e
        }
    })?;
    let commit = git.run(&["rev-parse", "FETCH_HEAD"]).await?;
    let commit = String::from_utf8_lossy(&commit).trim().to_owned();
    let candidates: Vec<&str> = if s.path.is_empty() {
        NAMES.to_vec()
    } else {
        vec![&s.path]
    };
    let mut found = None;
    for path in candidates {
        if let Some(text) = git.file(path).await? {
            found = Some((path.to_owned(), text));
            break;
        }
    }
    let Some((path, compose)) = found else {
        return Err(if s.path.is_empty() {
            "There is no compose file at the top of the repository. Enter its path.".into()
        } else {
            format!("{} is not in the repository.", s.path)
        });
    };
    let folder = path.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
    let mut env = String::new();
    for name in [".env", ".env.example"] {
        if let Some(text) = git.file(&format!("{folder}{name}")).await? {
            env = text;
            break;
        }
    }
    Ok(Fetched {
        compose,
        env,
        path,
        commit,
    })
}

#[derive(Deserialize)]
pub struct Preview {
    /// An existing stack: its stored address and token are used where `source` has none.
    #[serde(default)]
    stack: Option<String>,
    #[serde(default)]
    source: Option<Source>,
}

/// `POST /api/v1/git/compose`: the files as they are in the repository now. Saves nothing.
pub async fn preview(State(state): State<AppState>, Json(p): Json<Preview>) -> AppResult<Json<Value>> {
    manage(&state)?;
    let old = match &p.stack {
        Some(name) => stacks::git_source(&state, name).await?,
        None => None,
    };
    let mut s = p
        .source
        .or_else(|| old.clone())
        .ok_or_else(|| AppError::bad_request("This stack does not come from Git."))?;
    s.keep_token(old.as_ref()).map_err(AppError::bad_request)?;
    let f = fetch(&s).await.map_err(AppError::bad_request)?;
    let relative = stacks::uses_relative_paths(&f.compose);
    Ok(Json(json!({
        "compose": f.compose, "env": f.env, "path": f.path, "commit": f.commit,
        "hash": hash(&f.compose), "relative": relative,
        "changed": old.is_none_or(|o| o.hash != hash(&f.compose)),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(url: &str) -> Source {
        Source {
            url: url.into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_https_and_plain_names() {
        assert!(src("https://github.com/koopro/nexus.git").validate().is_ok());
        for bad in [
            "http://github.com/a/b",
            "ssh://git@github.com/a/b",
            "file:///etc",
            "ext::sh -c id",
            "--upload-pack=id",
            "https://user:pw@github.com/a/b",
            "https://github.com/",
        ] {
            assert!(src(bad).validate().is_err(), "{bad}");
        }
        for (branch, path) in [("--x", ""), ("", "../x"), ("", "/etc/passwd"), ("a b", ""), ("", "-x")] {
            let mut s = Source {
                branch: branch.into(),
                path: path.into(),
                ..src("https://example.com/a")
            };
            assert!(s.validate().is_err(), "{branch} {path}");
        }
    }

    #[test]
    fn a_token_stays_with_its_address() {
        let old = Source {
            token: "secret".into(),
            ..src("https://example.com/a")
        };
        let mut same = Source {
            token: MASK.into(),
            ..src("https://example.com/a")
        };
        same.keep_token(Some(&old)).unwrap();
        assert_eq!(same.token, "secret");
        let mut other = Source {
            token: MASK.into(),
            ..src("https://evil.example/a")
        };
        assert!(other.keep_token(Some(&old)).is_err());
        assert_eq!(old.view("")["token"], MASK);
    }

    #[test]
    fn notices_local_edits() {
        let s = Source {
            hash: hash("services: {}\n"),
            ..src("https://example.com/a")
        };
        assert_eq!(s.view("services: {}\r\n\n")["edited"], false);
        assert_eq!(s.view("services: { a: 1 }")["edited"], true);
    }
}
