//! `/api/v1/plugins`: every machine serves its own packages and connections; the panel reaches
//! them through the hub like any other agent API. Who may do what is decided by path in
//! `roles.rs`: reading is for viewers, `.../run/{action}` for operators, everything else
//! (installing, connecting, forms, `.../admin/{action}`) for admins.

use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    routing::any,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use super::{
    Conn, Installed, Plugins, Source, allowed, effective_risk, net, official,
    package::{Package, Risk, new_rights},
    sha256,
};
use crate::{
    AppState,
    error::{AppError, AppResult},
    selfupdate::SignedPlugins,
};

/// One handler for the whole tree: a route per endpoint would cost a full axum handler and
/// extractor set each (about 100 KB of binary for this file), for the same checks.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/plugins", any(root))
        .route("/api/v1/plugins/{*rest}", any(dispatch))
}

async fn root(State(st): State<AppState>, method: Method) -> AppResult<Json<Value>> {
    if method != Method::GET {
        return Err(AppError::new(StatusCode::METHOD_NOT_ALLOWED, "GET only"));
    }
    overview(&st).await.map(Json)
}

async fn dispatch(
    State(st): State<AppState>,
    method: Method,
    Path(rest): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let parts: Vec<&str> = rest.split('/').collect();
    let (get, post, put, delete) = (
        method == Method::GET,
        method == Method::POST,
        method == Method::PUT,
        method == Method::DELETE,
    );
    if post || put {
        // Like axum's Json: a JSON content type, so a plain HTML form can't post here.
        let json = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("application/json"));
        if !json {
            return Err(AppError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "Expected a JSON body.",
            ));
        }
    }
    let id = || parts.get(1).map(|s| (*s).to_owned()).unwrap_or_default();
    let v = match (parts.as_slice(), get, post, put, delete) {
        (["summary"], true, ..) => store(&st)?.summary().await,
        (["review"], _, true, _, _) => review(&st, parse(&body)?).await?,
        (["packages"], _, true, _, _) => install(&st, parse(&body)?).await?,
        (["packages", _], _, _, true, _) => edit_package(&st, id(), parse(&body)?).await?,
        (["packages", _], _, _, _, true) => remove_package(&st, id()).await?,
        (["connections"], _, true, _, _) => connect(&st, parse(&body)?).await?,
        (["connections", _], _, _, true, _) => edit_connection(&st, id(), parse(&body)?).await?,
        (["connections", _], _, _, _, true) => remove_connection(&st, id()).await?,
        (["connections", _, "pages", pg], true, ..) => page(&st, id(), pg).await?,
        (["connections", _, kind @ ("run" | "admin"), action], _, true, _, _) => {
            run(&st, id(), action, parse(&body)?, *kind == "admin").await?
        }
        (["connections", _, "forms", form], true, ..) => load_form(&st, id(), form).await?,
        (["connections", _, "forms", form], _, true, _, _) => save_form(&st, id(), form, parse(&body)?).await?,
        _ => return Err(AppError::not_found("no such plugin route")),
    };
    Ok(Json(v))
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> AppResult<T> {
    serde_json::from_slice(body).map_err(|e| bad(format!("bad request body: {e}")))
}

fn store(st: &AppState) -> AppResult<&Arc<Plugins>> {
    if !st.cfg.features.plugins {
        return Err(AppError::not_found(
            "Plugins are turned off on this machine ([features] plugins).",
        ));
    }
    Ok(&st.plugins)
}

fn bad(e: impl Into<String>) -> AppError {
    AppError::bad_request(e)
}

/// What the panel needs to draw a package: everything but the request details.
fn describe(p: &Package, i: Option<&Installed>) -> Value {
    let actions = super::to_map(p
        .actions
        .iter()
        .map(|(id, a)| {
            let inputs = super::to_map(a
                .params
                .iter()
                .filter(|(_, p)| p.label.is_some())
                .map(|(k, p)| (k.clone(), json!({ "kind": p.kind, "label": p.label, "min": p.min, "max": p.max }))));
            let risk = i.map_or(a.risk, |i| effective_risk(i, id, a.risk));
            (id.clone(), json!({
                "label": a.label, "risk": risk, "package_risk": a.risk, "confirm": a.confirm, "icon": a.icon, "inputs": inputs,
                "method": a.request.method, "path": a.request.path,
                "enabled": i.is_none_or(|i| !i.disabled.contains(id)),
            }))
        }));
    let forms = super::to_map(p
        .forms
        .iter()
        .map(|(id, f)| (id.clone(), json!({
            "title": f.title, "load": f.load, "save": format!("{} {}", format!("{:?}", f.save.method).to_uppercase(), f.save.path),
            "fields": f.fields.len(), "enabled": i.is_none_or(|i| !i.disabled.contains(id)),
        }))));
    json!({
        "id": p.id, "name": p.name, "version": p.version, "description": p.description, "author": p.author,
        "homepage": p.homepage, "icon": p.icon,
        "auth": { "label": p.connection.auth.label, "help": p.connection.auth.help, "header": p.connection.auth.header },
        "default_port": p.connection.default_port,
        "pages": p.pages.iter().map(|pg| json!({ "id": pg.id, "title": pg.title })).collect::<Vec<_>>(),
        "actions": actions, "forms": forms,
    })
}

fn conn_view(c: &Conn) -> Value {
    json!({
        "id": c.id, "package": c.package, "name": c.name, "url": c.url, "address": c.address, "lan": c.lan,
        "allow_http": c.allow_http, "readonly": c.readonly, "created": c.created, "has_secret": !c.secret.is_empty(),
    })
}

/// How the panel lists a package that can be installed.
pub fn catalog_entry(p: &Package, text: &str) -> Value {
    json!({ "id": p.id, "name": p.name, "version": p.version, "description": p.description, "icon": p.icon, "sha256": sha256(text) })
}

async fn overview(st: &AppState) -> AppResult<Value> {
    let s = store(st)?.saved.read().await;
    let packages: Vec<Value> = s
        .packages
        .iter()
        .map(|i| {
            let mut v = i
                .package
                .as_ref()
                .map_or_else(|| json!({ "id": i.id, "broken": true }), |p| describe(p, Some(i)));
            v["source"] = json!(i.source);
            v["sha256"] = json!(i.sha256);
            v["installed"] = json!(i.installed);
            v["disabled"] = json!(i.disabled);
            v["admin_only"] = json!(i.admin_only);
            // A newer official version that needs no new approval is offered as an update.
            if i.source == Source::Official
                && let Some(text) = official::get(&i.id)
                && sha256(text) != i.sha256
            {
                v["update"] = json!(Package::parse(text.as_bytes()).ok().map(|p| p.version));
            }
            v
        })
        .collect();
    let catalog: Vec<Value> = official::ALL
        .iter()
        .filter_map(|(_, text)| Some((Package::parse(text.as_bytes()).ok()?, *text)))
        .map(|(p, text)| catalog_entry(&p, text))
        .collect();
    Ok(json!({
        "packages": packages,
        "connections": s.connections.iter().map(conn_view).collect::<Vec<_>>(),
        "catalog": catalog,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source_ {
    /// An official package by id...
    #[serde(default)]
    official: Option<String>,
    /// ...or the text of a package file.
    #[serde(default)]
    text: Option<String>,
    /// For an official package that is not part of this Nexus: the release's signed list.
    #[serde(default)]
    signed: Option<SignedPlugins>,
}

fn package_from(st: &AppState, src: &Source_) -> AppResult<(String, Source, Package)> {
    let (text, source) = match (&src.official, &src.text) {
        (Some(id), None) => {
            let text = match (&src.signed, official::get(id)) {
                (Some(s), _) => st.selfupdate.official_package(s, id).map_err(AppError::forbidden)?,
                (None, Some(t)) => t.to_owned(),
                (None, None) => return Err(AppError::not_found("no such official plugin")),
            };
            (text, Source::Official)
        }
        (None, Some(t)) => (t.clone(), Source::File),
        _ => return Err(bad("give official or text")),
    };
    let p = Package::parse(text.as_bytes()).map_err(bad)?;
    if source == Source::File && official::get(&p.id).is_some() {
        return Err(bad(format!(
            "The id {} belongs to an official plugin. Install that one, or give your package another id.",
            p.id
        )));
    }
    Ok((text, source, p))
}

/// A file must not take over an official plugin's connections and their tokens.
fn keeps_origin(old: Option<&Installed>, source: Source) -> AppResult<()> {
    if source == Source::File && old.is_some_and(|o| o.source == Source::Official) {
        return Err(bad(
            "An official plugin with this id is installed. Give your package another id.",
        ));
    }
    Ok(())
}

/// `POST /api/v1/plugins/review`: what installing would allow, before anything is saved.
async fn review(st: &AppState, src: Source_) -> AppResult<Value> {
    let (text, source, p) = package_from(st, &src)?;
    let s = store(st)?.saved.read().await;
    let old = s.packages.iter().find(|i| i.id == p.id);
    keeps_origin(old, source)?;
    let mut v = describe(&p, None);
    v["source"] = json!(source);
    v["sha256"] = json!(sha256(&text));
    if let Some(old) = old {
        v["installed_version"] = json!(old.package.as_ref().map(|o| o.version.clone()));
        v["new_rights"] = json!(
            old.package
                .as_ref()
                .map_or_else(|| vec!["all".to_string()], |o| new_rights(o, &p))
        );
    }
    Ok(v)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallBody {
    #[serde(default)]
    official: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    signed: Option<SignedPlugins>,
    /// The SHA-256 the admin saw in the review; anything else is refused.
    sha256: String,
    #[serde(default)]
    disabled: Vec<String>,
}

/// `POST /api/v1/plugins/packages`: installs or updates a package after its review.
async fn install(st: &AppState, b: InstallBody) -> AppResult<Value> {
    let (text, source, p) = package_from(
        st,
        &Source_ {
            official: b.official,
            text: b.text,
            signed: b.signed,
        },
    )?;
    if sha256(&text) != b.sha256 {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "The package is not the one you reviewed. Review it again.",
        ));
    }
    let known = |id: &String| p.actions.contains_key(id) || p.forms.contains_key(id);
    if !b.disabled.iter().all(known) {
        return Err(bad("unknown action in disabled"));
    }
    let plugins = store(st)?;
    let mut s = plugins.saved.write().await;
    keeps_origin(s.packages.iter().find(|i| i.id == p.id), source)?;
    let entry = Installed {
        id: p.id.clone(),
        source,
        sha256: b.sha256,
        text,
        disabled: b.disabled,
        admin_only: vec![],
        installed: crate::users::now(),
        package: Some(Arc::new(p)),
    };
    match s.packages.iter_mut().find(|i| i.id == entry.id) {
        Some(old) => {
            let keep: Vec<String> = old
                .admin_only
                .iter()
                .filter(|a| entry.package.as_ref().unwrap().actions.contains_key(*a))
                .cloned()
                .collect();
            *old = Installed {
                admin_only: keep,
                ..entry
            };
        }
        None => s.packages.push(entry),
    }
    plugins.save(&s).await?;
    Ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditPackage {
    disabled: Vec<String>,
    admin_only: Vec<String>,
}

async fn edit_package(st: &AppState, id: String, b: EditPackage) -> AppResult<Value> {
    let plugins = store(st)?;
    let mut s = plugins.saved.write().await;
    let i = s
        .packages
        .iter_mut()
        .find(|i| i.id == id)
        .ok_or_else(|| AppError::not_found("no such plugin"))?;
    let p = i.package.clone().ok_or_else(|| bad("this package can't be read"))?;
    if !b
        .disabled
        .iter()
        .all(|a| p.actions.contains_key(a) || p.forms.contains_key(a))
        || !b
            .admin_only
            .iter()
            .all(|a| p.actions.get(a).is_some_and(|x| x.risk == Risk::Change))
    {
        return Err(bad("unknown action"));
    }
    i.disabled = b.disabled;
    i.admin_only = b.admin_only;
    plugins.save(&s).await?;
    Ok(json!({ "ok": true }))
}

async fn remove_package(st: &AppState, id: String) -> AppResult<Value> {
    let plugins = store(st)?;
    let mut s = plugins.saved.write().await;
    let before = s.packages.len();
    s.packages.retain(|i| i.id != id);
    if s.packages.len() == before {
        return Err(AppError::not_found("no such plugin"));
    }
    // Its connections and their tokens go too.
    s.connections.retain(|c| c.package != id);
    plugins.save(&s).await?;
    Ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnBody {
    #[serde(default)]
    package: Option<String>,
    name: String,
    url: String,
    /// Empty when editing: keep the saved token.
    #[serde(default)]
    secret: String,
    #[serde(default)]
    address: Option<std::net::IpAddr>,
    #[serde(default)]
    allow_http: bool,
    #[serde(default)]
    readonly: bool,
}

/// Checks a connection by asking the app's test path with the token.
async fn checked(p: &Package, b: &ConnBody, secret: &str) -> AppResult<(String, bool)> {
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(bad("Give the connection a name (up to 60 characters)."));
    }
    let base = net::parse_base(&b.url).map_err(bad)?;
    let (_, lan) = net::resolve(&base, b.address).await.map_err(bad)?;
    if base.scheme() == "http" && !lan {
        return Err(bad("Over the internet only https:// is allowed."));
    }
    if base.scheme() == "http" && !b.allow_http {
        return Err(bad(
            "http:// sends the token unencrypted. Use https://, or agree to http in the LAN.",
        ));
    }
    let probe = Conn {
        id: String::new(),
        package: p.id.clone(),
        name: name.to_owned(),
        url: base.to_string(),
        secret: secret.to_owned(),
        address: b.address,
        lan,
        allow_http: b.allow_http,
        readonly: true,
        created: 0,
    };
    super::get_json(&probe, p, &p.connection.test)
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e))?;
    Ok((base.to_string(), lan))
}

async fn connect(st: &AppState, b: ConnBody) -> AppResult<Value> {
    let plugins = store(st)?;
    let pkg_id = b.package.clone().ok_or_else(|| bad("which plugin?"))?;
    let p = {
        let s = plugins.saved.read().await;
        s.packages
            .iter()
            .find(|i| i.id == pkg_id)
            .and_then(|i| i.package.clone())
            .ok_or_else(|| AppError::not_found("install the plugin first"))?
    };
    let (url, lan) = checked(&p, &b, &b.secret).await?;
    let mut s = plugins.saved.write().await;
    if s.connections.len() >= 50 {
        return Err(bad("at most 50 connections"));
    }
    let c = Conn {
        id: super::new_id(),
        package: pkg_id,
        name: b.name.trim().to_owned(),
        url,
        secret: b.secret,
        address: b.address,
        lan,
        allow_http: b.allow_http,
        readonly: b.readonly,
        created: crate::users::now(),
    };
    let view = conn_view(&c);
    s.connections.push(c);
    plugins.save(&s).await?;
    Ok(view)
}

async fn edit_connection(st: &AppState, id: String, b: ConnBody) -> AppResult<Value> {
    let plugins = store(st)?;
    let (c, _, p) = plugins
        .open(&id)
        .await
        .ok_or_else(|| AppError::not_found("no such connection"))?;
    // A new address needs the token again, so a stolen session can't send it elsewhere.
    let moved = net::parse_base(&b.url).map(|u| u.to_string()).ok() != Some(c.url.clone()) || b.address != c.address;
    if moved && b.secret.is_empty() {
        return Err(bad("The address changed: enter the token again."));
    }
    let secret = if b.secret.is_empty() {
        c.secret.clone()
    } else {
        b.secret.clone()
    };
    let (url, lan) = checked(&p, &b, &secret).await?;
    let mut s = plugins.saved.write().await;
    let c = s
        .connections
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or_else(|| AppError::not_found("no such connection"))?;
    c.name = b.name.trim().to_owned();
    c.url = url;
    c.secret = secret;
    c.address = b.address;
    c.lan = lan;
    c.allow_http = b.allow_http;
    c.readonly = b.readonly;
    let view = conn_view(c);
    plugins.save(&s).await?;
    Ok(view)
}

async fn remove_connection(st: &AppState, id: String) -> AppResult<Value> {
    let plugins = store(st)?;
    let mut s = plugins.saved.write().await;
    let before = s.connections.len();
    s.connections.retain(|c| c.id != id);
    if before == s.connections.len() {
        return Err(AppError::not_found("no such connection"));
    }
    plugins.save(&s).await?;
    Ok(json!({ "ok": true }))
}

async fn page(st: &AppState, id: String, page: &str) -> AppResult<Value> {
    let (c, i, p) = store(st)?
        .open(&id)
        .await
        .ok_or_else(|| AppError::not_found("no such connection"))?;
    let pg = p
        .pages
        .iter()
        .find(|x| x.id == page)
        .ok_or_else(|| AppError::not_found("no such page"))?;
    Ok(super::render(&c, &i, &p, pg).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunBody {
    #[serde(default)]
    params: Map<String, Value>,
}

async fn run(st: &AppState, id: String, action: &str, b: RunBody, as_admin: bool) -> AppResult<Value> {
    let (c, i, p) = store(st)?
        .open(&id)
        .await
        .ok_or_else(|| AppError::not_found("no such connection"))?;
    let act = p
        .actions
        .get(action)
        .ok_or_else(|| AppError::not_found("no such action"))?;
    if !allowed(&c, &i, action) {
        return Err(AppError::forbidden("This action is turned off for this connection."));
    }
    // Admin actions only through the admin route, which roles.rs keeps for admins.
    if effective_risk(&i, action, act.risk) == Risk::Admin && !as_admin {
        return Err(AppError::forbidden("Only admins can do this."));
    }
    let vals = super::action_params(act, &b.params).map_err(bad)?;
    super::run_action(&c, &p, action, &vals)
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e))?;
    Ok(json!({ "ok": true }))
}

async fn load_form(st: &AppState, id: String, form: &str) -> AppResult<Value> {
    let (c, i, p) = store(st)?
        .open(&id)
        .await
        .ok_or_else(|| AppError::not_found("no such connection"))?;
    let f = p.forms.get(form).ok_or_else(|| AppError::not_found("no such form"))?;
    if !allowed(&c, &i, form) {
        return Err(AppError::forbidden("This form is turned off for this connection."));
    }
    let current = super::get_json(&c, &p, &f.load)
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e))?;
    let fields: Vec<Value> = f
        .fields
        .iter()
        .map(|x| json!({ "field": x.field, "label": x.label, "type": x.kind, "help": x.help, "options": x.options, "min": x.min, "max": x.max, "value": super::scalar(current.pointer(&x.field)) }))
        .collect();
    Ok(json!({ "title": f.title, "help": f.help, "fields": fields }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveForm {
    /// Pointer -> new value, only for fields of the form.
    values: Map<String, Value>,
}

async fn save_form(st: &AppState, id: String, form: &str, b: SaveForm) -> AppResult<Value> {
    let (c, i, p) = store(st)?
        .open(&id)
        .await
        .ok_or_else(|| AppError::not_found("no such connection"))?;
    let f = p.forms.get(form).ok_or_else(|| AppError::not_found("no such form"))?;
    if !allowed(&c, &i, form) {
        return Err(AppError::forbidden("This form is turned off for this connection."));
    }
    for (ptr, v) in &b.values {
        let field = f
            .fields
            .iter()
            .find(|x| &x.field == ptr)
            .ok_or_else(|| bad(format!("{ptr} is not part of this form")))?;
        if !super::field_ok(field, v) {
            return Err(bad(format!("{ptr}: not a valid value")));
        }
    }
    // Over WebSocket: the command with only the changed fields.
    if f.save.method == super::package::Method::Ws {
        let mut cmd = f.save.body.clone().unwrap_or_else(|| json!({}));
        for (ptr, v) in b.values {
            cmd[&ptr[1..]] = v;
        }
        cmd["type"] = json!(f.save.path);
        net::ha_command(&super::target(&c).map_err(bad)?, &c.secret, cmd)
            .await
            .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e))?;
        return Ok(json!({ "ok": true }));
    }
    // Read the whole object again, change only the form's fields, send it back whole.
    let mut current = super::get_json(&c, &p, &f.load)
        .await
        .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e))?;
    if !current.is_object() {
        return Err(AppError::new(
            StatusCode::BAD_GATEWAY,
            "The app's settings are not an object.",
        ));
    }
    for (ptr, v) in b.values {
        let slot = current
            .pointer_mut(&ptr)
            .ok_or_else(|| bad(format!("{ptr} is not in the app's settings")))?;
        *slot = v;
    }
    let method = match f.save.method {
        super::package::Method::Post => reqwest::Method::POST,
        super::package::Method::Put => reqwest::Method::PUT,
        super::package::Method::Delete | super::package::Method::Ws => return Err(bad("forms can't delete")),
    };
    let (h, v) = super::auth_header(&p, &c.secret).map_err(bad)?;
    let (status, _) = net::send(
        &super::target(&c).map_err(bad)?,
        (&h, &v),
        method,
        &f.save.path,
        Some(&current),
    )
    .await
    .map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, e))?;
    if !(200..300).contains(&status) {
        return Err(AppError::new(
            StatusCode::BAD_GATEWAY,
            format!("{} answered HTTP {status}.", p.name),
        ));
    }
    Ok(json!({ "ok": true }))
}
