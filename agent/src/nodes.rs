//! Hub side: the list of other machines and a proxy that forwards panel requests to them.
//!
//! The panel only ever talks to its own hub at `/api/nodes/{node}/...`. For `local` the request
//! goes to this process's own API; for any other node it is forwarded with that node's token,
//! so node tokens never reach the browser.

use std::{path::PathBuf, time::Duration};

use axum::{
    Json, Router,
    body::Body,
    extract::{
        FromRequestParts, Path, Request, State,
        ws::{self, WebSocketUpgrade},
    },
    http::{HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};
use tower::ServiceExt;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

pub const LOCAL: &str = "local";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub url: String,
    pub token: String,
}

pub struct Registry {
    path: PathBuf,
    nodes: RwLock<Vec<Node>>,
}

impl Registry {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Self> {
        let path = data_dir.join("nodes.json");
        let nodes = match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            nodes: RwLock::new(nodes),
        })
    }

    async fn save(&self, nodes: &[Node]) -> anyhow::Result<()> {
        if let Some(dir) = self.path.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let tmp = self.path.with_extension("json.tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(nodes)?).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await?;
        }
        tokio::fs::rename(&tmp, &self.path).await?;
        Ok(())
    }

    pub async fn get(&self, id: &str) -> Option<Node> {
        self.nodes.read().await.iter().find(|n| n.id == id).cloned()
    }

    pub async fn all(&self) -> Vec<Node> {
        self.nodes.read().await.clone()
    }
}

#[derive(Serialize)]
struct NodeView {
    id: String,
    name: String,
    url: Option<String>,
    local: bool,
}

pub async fn list(State(state): State<AppState>) -> Json<Value> {
    let mut out = vec![NodeView {
        id: LOCAL.into(),
        name: state.cfg.display_name(),
        url: None,
        local: true,
    }];
    out.extend(state.registry.nodes.read().await.iter().map(|n| NodeView {
        id: n.id.clone(),
        name: n.name.clone(),
        url: Some(n.url.clone()),
        local: false,
    }));
    Json(json!(out))
}

#[derive(Deserialize)]
pub struct AddNode {
    name: String,
    url: String,
    token: String,
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "node".into() } else { s }
}

pub async fn add(State(state): State<AppState>, Json(body): Json<AddNode>) -> AppResult<Json<Value>> {
    let url = body.url.trim().trim_end_matches('/').to_string();
    let parsed =
        reqwest::Url::parse(&url).map_err(|_| AppError::bad_request("URL must look like http://192.168.1.50:8790"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::bad_request("URL must start with http:// or https://"));
    }
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("name is required"));
    }

    // Prove the node answers and the token is right before saving it.
    let info = state
        .http
        .get(format!("{url}/api/v1/info"))
        .bearer_auth(body.token.trim())
        .send()
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, format!("could not reach {url}: {e}")))?;
    if info.status() == StatusCode::UNAUTHORIZED {
        return Err(AppError::bad_request("the node rejected that token"));
    }
    if !info.status().is_success() {
        return Err(AppError::new(
            StatusCode::BAD_GATEWAY,
            format!("node answered {}", info.status()),
        ));
    }

    let mut nodes = state.registry.nodes.write().await;
    let base = slug(name);
    let mut id = base.clone();
    let mut i = 2;
    while id == LOCAL || nodes.iter().any(|n| n.id == id) {
        id = format!("{base}-{i}");
        i += 1;
    }
    let node = Node {
        id: id.clone(),
        name: name.into(),
        url,
        token: body.token.trim().into(),
    };
    let mut next = nodes.clone();
    next.push(node);
    state.registry.save(&next).await?;
    *nodes = next;
    tracing::info!(node = %id, "node added");
    Ok(Json(json!({ "id": id })))
}

pub async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let mut nodes = state.registry.nodes.write().await;
    let next: Vec<Node> = nodes.iter().filter(|n| n.id != id).cloned().collect();
    if next.len() == nodes.len() {
        return Err(AppError::not_found("no such node"));
    }
    state.registry.save(&next).await?;
    *nodes = next;
    tracing::info!(node = %id, "node removed");
    Ok(Json(json!({ "ok": true })))
}

/// `/api/nodes/{node}/{*rest}` → `/api/v1/{rest}` on that node.
pub async fn proxy(
    State(state): State<AppState>,
    local_api: Router,
    node_id: String,
    rest: String,
    req: Request,
) -> Response {
    // `rest` arrives percent-decoded, so `%2e%2e%2f` would become `../` and climb out of
    // /api/v1 on the node. Only plain path segments are forwarded.
    if !safe_rest(&rest) {
        return AppError::bad_request("bad path").into_response();
    }
    let agent_path = format!("/api/v1/{rest}");
    // Check the actual, decoded route before replacing the caller's credentials with the
    // remote machine token. Local and remote dispatch must agree on the caller's role.
    let Some(who) = req.extensions().get::<crate::auth::Principal>() else {
        return AppError::new(StatusCode::UNAUTHORIZED, "not signed in").into_response();
    };
    if let Some(need) = crate::roles::required(req.method(), &agent_path)
        && who.role() < need
    {
        return AppError::forbidden(format!(
            "Your role ({}) can't do this. Ask an admin for the {} role.",
            who.role().as_str(),
            need.as_str(),
        ))
        .into_response();
    }
    let query = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    let path = format!("{agent_path}{query}");

    if node_id == LOCAL {
        // Build a fresh request so the outer route's path params don't leak into the inner one.
        // Only the connection upgrade handle is carried over, for WebSockets.
        let (mut parts, body) = req.into_parts();
        let Ok(uri) = path.parse::<Uri>() else {
            return AppError::bad_request("bad path").into_response();
        };
        let mut inner = Request::new(body);
        *inner.method_mut() = parts.method;
        *inner.uri_mut() = uri;
        *inner.version_mut() = parts.version;
        *inner.headers_mut() = parts.headers;
        if let Some(up) = parts.extensions.remove::<hyper::upgrade::OnUpgrade>() {
            inner.extensions_mut().insert(up);
        }
        return local_api.oneshot(inner).await.into_response();
    }

    let Some(node) = state.registry.get(&node_id).await else {
        return AppError::not_found("no such node").into_response();
    };
    let target = format!("{}{path}", node.url);

    let is_ws = req
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));

    if is_ws {
        let (mut parts, _) = req.into_parts();
        match WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
            Ok(ws) => {
                let scoped = stack_log_path(&rest);
                let ws = if scoped {
                    ws.max_message_size(1024).max_frame_size(1024)
                } else {
                    ws
                };
                proxy_ws(ws, target, node.token, scoped).await
            }
            Err(e) => e.into_response(),
        }
    } else {
        proxy_http(&state, req, target, &node.token)
            .await
            .unwrap_or_else(|e| e.into_response())
    }
}

fn safe_rest(rest: &str) -> bool {
    !rest.is_empty()
        && rest.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
        && !rest
            .chars()
            .any(|c| matches!(c, '?' | '#' | '\\' | '%') || c.is_control() || c.is_whitespace())
}

async fn proxy_http(state: &AppState, req: Request, target: String, token: &str) -> AppResult<Response> {
    let method = req.method().clone();
    let content_type = req.headers().get(header::CONTENT_TYPE).cloned();
    let body = axum::body::to_bytes(req.into_body(), 4 * 1024 * 1024)
        .await
        .map_err(|_| AppError::bad_request("request body too large"))?;

    let mut out = state.http.request(method, &target).bearer_auth(token).body(body);
    if let Some(ct) = content_type {
        out = out.header(header::CONTENT_TYPE, ct);
    }
    let res = out
        .send()
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, format!("node unreachable: {e}")))?;

    let status = res.status();
    let ct = res.headers().get(header::CONTENT_TYPE).cloned();
    let mut response = Response::builder().status(status);
    if let Some(ct) = ct {
        response = response.header(header::CONTENT_TYPE, ct);
    }
    Ok(response
        .body(Body::from_stream(res.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response()))
}

fn stack_log_path(path: &str) -> bool {
    let mut parts = path.split('/');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()),
        (Some("stacks"), Some(_), Some("container-logs"), Some(_), None)
    )
}

pub(crate) const STACK_LOG_TTL: Duration = Duration::from_secs(15 * 60);
const STACK_LOG_SEND_TIMEOUT: Duration = Duration::from_secs(4);

// Opt in only for the new stack log stream (terminal and existing log behavior unchanged).
pub(crate) async fn relay_send<S, M>(sink: &mut S, message: M, scoped: bool) -> bool
where
    S: futures_util::Sink<M> + Unpin,
{
    if scoped {
        tokio::time::timeout(STACK_LOG_SEND_TIMEOUT, sink.send(message))
            .await
            .is_ok_and(|r| r.is_ok())
    } else {
        sink.send(message).await.is_ok()
    }
}

async fn proxy_ws(ws: WebSocketUpgrade, target: String, token: String, scoped: bool) -> Response {
    let url = if let Some(rest) = target.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = target.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        target
    };
    let mut upstream_req = match url.as_str().into_client_request() {
        Ok(r) => r,
        Err(e) => return AppError::bad_request(format!("bad node url: {e}")).into_response(),
    };
    match HeaderValue::from_str(&format!("Bearer {token}")) {
        Ok(v) => {
            upstream_req.headers_mut().insert(header::AUTHORIZATION, v);
        }
        Err(_) => return AppError::bad_request("bad node token").into_response(),
    }

    // Connect before upgrading so a refused session shows up as an HTTP error in the panel.
    let upstream_caps = scoped.then(|| {
        tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(8192))
            .max_frame_size(Some(8192))
    });
    let upstream = match tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async_with_config(upstream_req, upstream_caps, false),
    )
    .await
    {
        Ok(Ok((s, _))) => s,
        Ok(Err(tungstenite::Error::Http(res))) => {
            let status = StatusCode::from_u16(res.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let body = res
                .body()
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v.get("error").and_then(Value::as_str).map(String::from))
                .unwrap_or_else(|| format!("node answered {status}"));
            return AppError::new(status, msg).into_response();
        }
        Ok(Err(e)) => return AppError::new(StatusCode::BAD_GATEWAY, format!("node unreachable: {e}")).into_response(),
        Err(_) => return AppError::new(StatusCode::GATEWAY_TIMEOUT, "node did not answer").into_response(),
    };

    ws.on_upgrade(move |client| async move {
        let (mut up_tx, mut up_rx) = upstream.split();
        let (mut cl_tx, mut cl_rx) = client.split();
        // Leave the node the short send grace period to report its own expiry.
        let deadline = tokio::time::sleep(STACK_LOG_TTL + STACK_LOG_SEND_TIMEOUT);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline, if scoped => break,
                m = cl_rx.next() => {
                    let Some(Ok(m)) = m else { break };
                    let fwd = match m {
                        ws::Message::Text(_) | ws::Message::Binary(_) if scoped => continue,
                        ws::Message::Text(t) => tungstenite::Message::Text(t.as_str().into()),
                        ws::Message::Binary(b) => tungstenite::Message::Binary(b),
                        ws::Message::Ping(b) => tungstenite::Message::Ping(b),
                        ws::Message::Pong(b) => tungstenite::Message::Pong(b),
                        ws::Message::Close(_) => break,
                    };
                    if !relay_send(&mut up_tx, fwd, scoped).await { break; }
                }
                m = up_rx.next() => {
                    let Some(Ok(m)) = m else { break };
                    let fwd = match m {
                        tungstenite::Message::Text(t) => ws::Message::Text(t.as_str().into()),
                        tungstenite::Message::Binary(b) => ws::Message::Binary(b),
                        tungstenite::Message::Ping(b) => ws::Message::Ping(b),
                        tungstenite::Message::Pong(b) => ws::Message::Pong(b),
                        tungstenite::Message::Close(_) => break,
                        tungstenite::Message::Frame(_) => continue,
                    };
                    if !relay_send(&mut cl_tx, fwd, scoped).await { break; }
                }
            }
        }
        let _ = relay_send(&mut up_tx, tungstenite::Message::Close(None), scoped).await;
        let _ = relay_send(&mut cl_tx, ws::Message::Close(None), scoped).await;
    })
}

#[cfg(test)]
mod tests {
    use super::{safe_rest, slug, stack_log_path};

    #[test]
    fn only_stack_log_relays_have_the_scoped_transport_policy() {
        assert!(stack_log_path("stacks/media/container-logs/abc"));
        assert!(!stack_log_path("stacks/media/container-logs/abc/extra"));
        assert!(!stack_log_path("containers/abc/exec"));
        assert!(!stack_log_path("containers/abc/logs"));
        assert!(!stack_log_path("shell"));
    }

    #[test]
    fn proxy_paths_stay_inside_the_api() {
        assert!(safe_rest("system"));
        assert!(safe_rest("containers/abc123/exec"));
        assert!(!safe_rest("../panel"));
        assert!(!safe_rest("containers/../../etc"));
        assert!(!safe_rest("system?x=1"));
        assert!(!safe_rest("a//b"));
        assert!(!safe_rest("a\\b"));
        assert!(!safe_rest(""));
    }

    #[test]
    fn slugs_are_url_safe() {
        assert_eq!(slug("Raspberry Pi 4"), "raspberry-pi-4");
        assert_eq!(slug("  NAS / Media!! "), "nas-media");
        assert_eq!(slug("???"), "node");
    }
}
