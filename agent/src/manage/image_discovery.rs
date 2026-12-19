//! Optional public Docker Hub discovery. No pulls, registry logins, arbitrary URLs or redirects.
use std::{
    collections::{BTreeSet, HashMap},
    sync::OnceLock,
    time::Duration,
};

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use bollard::query_parameters::SearchImagesOptions;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

const LIMIT: usize = 12;
const MAX_BODY: usize = 256 * 1024;
static REQUESTS: Semaphore = Semaphore::const_new(2);
static HTTP: OnceLock<Option<reqwest::Client>> = OnceLock::new();

#[derive(Deserialize)]
pub struct DiscoveryQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    official: bool,
    #[serde(default)]
    popular: bool,
}

#[derive(Serialize)]
pub struct Repository {
    repo: String,
    official: bool,
    stars: Option<u64>,
    pulls: Option<u64>,
}

#[derive(Deserialize)]
pub struct TagsQuery {
    repo: String,
}

#[derive(Serialize)]
pub struct Tag {
    name: String,
    digest: Option<String>,
    platforms: BTreeSet<String>,
}

#[derive(Deserialize)]
struct HubPage<T> {
    results: Vec<T>,
}

#[derive(Deserialize)]
struct HubRepo {
    name: String,
    namespace: String,
    pull_count: Option<u64>,
    is_private: bool,
}

#[derive(Deserialize)]
struct HubTag {
    name: String,
    digest: Option<String>,
    #[serde(default)]
    images: Vec<HubImage>,
}

#[derive(Deserialize)]
struct HubImage {
    os: Option<String>,
    architecture: Option<String>,
    variant: Option<String>,
}

fn repository_part(s: &str) -> bool {
    let edge = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    s.len() <= 100
        && s.as_bytes().first().is_some_and(edge)
        && s.as_bytes().last().is_some_and(edge)
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.'))
        && !s.contains("..")
}

fn repo_parts(repo: &str) -> Option<(&str, &str)> {
    let (namespace, name) = repo.split_once('/').unwrap_or(("library", repo));
    (repository_part(namespace) && repository_part(name)).then_some((namespace, name))
}

fn tag_name(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag
            .as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        && tag
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

fn digest(s: &str) -> bool {
    s.strip_prefix("sha256:")
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
}

fn busy() -> AppError {
    AppError::new(StatusCode::TOO_MANY_REQUESTS, "Image discovery is busy or rate limited")
}
fn unavailable() -> AppError {
    AppError::unavailable("Docker Hub discovery is unavailable")
}

async fn hub<T: for<'a> Deserialize<'a>>(path: &str, query: &[(&str, &str)]) -> AppResult<HubPage<T>> {
    let client = HTTP
        .get_or_init(|| {
            reqwest::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(6))
                .build()
                .ok()
        })
        .as_ref()
        .ok_or_else(unavailable)?;
    // Every path is fixed or contains only validated repository components. This separate
    // client cannot send stored registry credentials or carry hub authentication headers.
    let mut url = reqwest::Url::parse(&format!("https://hub.docker.com{path}")).map_err(|_| unavailable())?;
    url.query_pairs_mut().extend_pairs(query);
    let mut res = client.get(url).send().await.map_err(|_| unavailable())?;
    if res.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(busy());
    }
    if !res.status().is_success() || res.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err(unavailable());
    }
    let mut buf = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > MAX_BODY.saturating_sub(buf.len()) {
            return Err(unavailable());
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).map_err(|_| unavailable())
}

pub async fn discover(
    State(state): State<AppState>,
    Query(query): Query<DiscoveryQuery>,
) -> AppResult<Json<Vec<Repository>>> {
    let docker = super::manage(&state)?;
    let q = query.q.trim();
    // An unqualified repository fragment only: never let the engine select another registry.
    if (!q.is_empty() && (!repository_part(q) || q.len() > 64))
        || (!query.popular && q.is_empty())
        || (query.popular && !q.is_empty())
    {
        return Err(AppError::bad_request(
            "Enter a Docker Hub image name without a registry, namespace or tag",
        ));
    }
    let _permit = REQUESTS.try_acquire().map_err(|_| busy())?;
    if query.popular {
        // Try the documented descending order first. Some Hub deployments have returned
        // the ascending page for that parameter. Check actual pull counts before labeling
        // results popular, and try the other order at most once. No auth or pagination.
        for order in ["-pull_count", "pull_count"] {
            let response: HubPage<HubRepo> = hub(
                "/v2/namespaces/library/repositories",
                &[("page_size", "12"), ("ordering", order)],
            )
            .await?;
            let rows: Vec<_> = response
                .results
                .into_iter()
                .take(LIMIT)
                .filter(|r| {
                    r.namespace == "library" && !r.is_private && repository_part(&r.name) && r.pull_count.is_some()
                })
                .map(|r| Repository {
                    repo: format!("library/{}", r.name),
                    official: true,
                    stars: None,
                    pulls: r.pull_count,
                })
                .collect();
            if !rows.is_empty() && rows.windows(2).all(|pair| pair[0].pulls >= pair[1].pulls) {
                return Ok(Json(rows));
            }
        }
        return Err(unavailable());
    }
    let rows = tokio::time::timeout(
        Duration::from_secs(6),
        docker.search_images(SearchImagesOptions {
            term: q.to_owned(),
            limit: Some(LIMIT as i32),
            filters: query
                .official
                .then(|| HashMap::from([("is-official".into(), vec!["true".into()])])),
        }),
    )
    .await
    .map_err(|_| unavailable())?
    .map_err(|e| match e {
        bollard::errors::Error::DockerResponseServerError { status_code: 429, .. } => busy(),
        _ => unavailable(),
    })?;
    let mut rows: Vec<_> = rows
        .into_iter()
        .take(LIMIT)
        .filter_map(|r| {
            let (namespace, name) = repo_parts(r.name.as_deref()?)?;
            let official = r.is_official == Some(true) && namespace == "library";
            if (query.official && !official) || (namespace == "library" && !official) {
                return None;
            }
            Some(Repository {
                repo: format!("{namespace}/{name}"),
                official,
                stars: r.star_count.and_then(|n| u64::try_from(n).ok()),
                pulls: None,
            })
        })
        .collect();
    rows.sort_by(|a, b| b.stars.cmp(&a.stars).then_with(|| a.repo.cmp(&b.repo)));
    Ok(Json(rows))
}

pub async fn tags(State(state): State<AppState>, Query(query): Query<TagsQuery>) -> AppResult<Json<Vec<Tag>>> {
    super::manage(&state)?;
    let (namespace, name) =
        repo_parts(&query.repo).ok_or_else(|| AppError::bad_request("Invalid Docker Hub repository name"))?;
    let _permit = REQUESTS.try_acquire().map_err(|_| busy())?;
    let path = format!("/v2/namespaces/{namespace}/repositories/{name}/tags");
    let rows: HubPage<HubTag> = hub(&path, &[("page_size", "12")]).await?;
    Ok(Json(
        rows.results
            .into_iter()
            .take(LIMIT)
            .filter(|r| tag_name(&r.name))
            .map(|r| Tag {
                name: r.name,
                digest: r.digest.filter(|s| digest(s)),
                platforms: r
                    .images
                    .into_iter()
                    .filter_map(|platform| {
                        let os = platform.os.filter(|s| repository_part(s) && s != "unknown")?;
                        let arch = platform.architecture.filter(|s| repository_part(s) && s != "unknown")?;
                        Some(match platform.variant.filter(|s| repository_part(s)) {
                            Some(variant) => format!("{os}/{arch}/{variant}"),
                            None => format!("{os}/{arch}"),
                        })
                    })
                    .take(24)
                    .collect(),
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_docker_hub_namespace_and_repository_segments() {
        assert_eq!(repo_parts("alpine"), Some(("library", "alpine")));
        assert_eq!(repo_parts("linuxserver/plex"), Some(("linuxserver", "plex")));
        for input in [
            "",
            "../secrets",
            "http://host",
            "a/%2Fn",
            "host:443/x",
            "a/b/c",
            "a//b",
            "a/b?x=y",
            "a/b#f",
            "a/b:latest",
            "a/b@sha256:x",
        ] {
            assert_eq!(repo_parts(input), None);
        }
    }

    #[test]
    fn hub_payload_only_returns_valid_digests_and_tag_syntax() {
        assert!(digest(&format!("sha256:{}", "a".repeat(64))));
        assert!(!digest(&format!("sha256:{}", "X".repeat(64))));
        assert!(tag_name("3.22-armv7"));
        assert!(!tag_name("tag@digest"));
        assert!(!tag_name("./tag"));
    }
}
