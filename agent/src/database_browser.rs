//! Restricted recorder for the official local database presets. No raw queries, remote URIs or stored passwords.
use std::time::Duration;

use anyhow::{Context, bail};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use bollard::{
    Docker,
    container::LogOutput,
    exec::{StartExecOptions, StartExecResults},
    models::ExecConfig,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, sync::Semaphore};

use crate::{
    AppState,
    auth::Principal,
    error::{AppError, AppResult},
    users::Role,
};

pub(crate) const PG_IMAGE: &str =
    "postgres:17-bookworm@sha256:b05ed042e6779f57c6a9b67eb475035c254a7ac8b6dfb1280491aa5bd83da3b8";
pub(crate) const MONGO_IMAGE: &str =
    "mongo:8.0-noble@sha256:6fe1fa3359df93c70add59458a3b799dfb9bed3354909ce77d8026227986248e";
const OUTPUT_LIMIT: usize = 262_144;
const PAGE: usize = 25;
static SLOTS: Semaphore = Semaphore::const_new(2);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/database-browser", get(availability))
        .route("/api/database-browser/{id}", post(run))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

fn is_admin(who: &Principal) -> bool {
    matches!(who, Principal::User(u) if u.role == Role::Admin)
}

fn available(state: &AppState) -> bool {
    state.cfg.features.database_browser
        && state.cfg.features.container_exec
        && state.cfg.features.docker
        && state.cfg.features.docker_manage
        && state.docker.is_some()
}

async fn availability(State(state): State<AppState>, Extension(who): Extension<Principal>) -> AppResult<Json<Value>> {
    if !is_admin(&who) {
        return Err(AppError::forbidden("A signed-in administrator is required."));
    }
    Ok(Json(json!({"enabled":available(&state)})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    username: String,
    password: String,
    database: String,
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    List,
    Rows {
        schema: String,
        table: String,
        offset: usize,
    },
    Update {
        schema: String,
        table: String,
        key: String,
        field: String,
        id: String,
        before: String,
        after: String,
    },
}

fn ident(s: &str) -> bool {
    let mut chars = s.bytes();
    s.len() <= 63
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn scalar(s: &str) -> bool {
    if s.len() > 4096 {
        return false;
    }
    serde_json::from_str::<Value>(s).is_ok_and(|v| match v {
        Value::Array(_) => false,
        Value::Object(o) => {
            o.len() == 1
                && o.iter().all(|(k, v)| {
                    matches!(
                        k.as_str(),
                        "$numberInt" | "$numberLong" | "$numberDouble" | "$numberDecimal"
                    ) && v.as_str().is_some_and(|s| {
                        s.len() < 128 && s.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b))
                    })
                })
        }
        _ => true,
    })
}

fn credential_and_scope(req: &Request) -> AppResult<()> {
    if !ident(&req.username)
        || !ident(&req.database)
        || ["postgres", "root", "admin", "nexus_admin"]
            .iter()
            .any(|n| req.username.eq_ignore_ascii_case(n))
        || req.database.starts_with("pg_")
        || ["postgres", "template0", "template1", "admin", "local", "config"].contains(&req.database.as_str())
        || req.password.is_empty()
        || req.password.len() > 512
        || req.password.chars().any(|c| c.is_control())
    {
        return Err(AppError::bad_request(
            "Use a dedicated non-admin account and an application database.",
        ));
    }
    let valid_target = |s: &str, t: &str| ident(s) && ident(t) && !s.starts_with("pg_") && s != "information_schema";
    let ok = match &req.operation {
        Operation::List => true,
        Operation::Rows { schema, table, offset } => valid_target(schema, table) && *offset <= 500,
        Operation::Update {
            schema,
            table,
            key,
            field,
            id,
            before,
            after,
        } => {
            valid_target(schema, table)
                && ident(field)
                && ident(key)
                && field != key
                && field != "_id"
                && id.len() <= 512
                && serde_json::from_str::<Value>(id).is_ok_and(|v| !v.is_array() && !v.is_null())
                && scalar(before)
                && scalar(after)
        }
    };
    if !ok {
        return Err(AppError::bad_request("Invalid table, page, or single-field change."));
    }
    Ok(())
}

pub(crate) fn is_secure_origin(headers: &HeaderMap) -> bool {
    headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| reqwest::Url::parse(s).ok())
        .is_some_and(|u| {
            u.scheme() == "https"
                || (u.scheme() == "http" && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
        })
}

async fn run(
    State(state): State<AppState>,
    Extension(who): Extension<Principal>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> AppResult<(HeaderMap, Json<Value>)> {
    if !is_admin(&who) || !is_secure_origin(&headers) {
        return Err(AppError::forbidden(
            "Use an administrator session over HTTPS or local loopback.",
        ));
    }
    if !available(&state) {
        return Err(AppError::forbidden("The local database browser is disabled."));
    }
    credential_and_scope(&req)?;
    if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::bad_request("Select a local database container."));
    }
    let _slot = SLOTS
        .try_acquire()
        .map_err(|_| AppError::unavailable("Database browser is busy."))?;
    let d = state
        .docker
        .as_ref()
        .ok_or_else(|| AppError::unavailable("Docker is not available."))?;
    let c = d
        .inspect_container(&id, None)
        .await
        .map_err(|_| AppError::not_found("Database container not available."))?;
    let config = c
        .config
        .as_ref()
        .ok_or_else(|| AppError::not_found("Not a Nexus database preset."))?;
    let labels = config
        .labels
        .as_ref()
        .ok_or_else(|| AppError::not_found("Not a Nexus database preset."))?;
    let project = labels.get("com.docker.compose.project").filter(|s| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
    });
    let mode = c.host_config.as_ref().and_then(|cfg| cfg.network_mode.as_deref());
    if !c.state.as_ref().and_then(|s| s.running).unwrap_or(false)
        || labels.get("com.docker.compose.service").is_none_or(|s| s != "db")
        || project.is_none_or(|p| mode != Some(format!("{p}_private").as_str()))
    {
        return Err(AppError::bad_request(
            "Use a running, unchanged Nexus database preset on the hub.",
        ));
    }
    let (cmd, input, user) = match config.image.as_deref() {
        Some(PG_IMAGE) => {
            if matches!(&req.operation, Operation::Update { before, after, .. }
                if before.trim_start().starts_with('{') || after.trim_start().starts_with('{'))
            {
                return Err(AppError::bad_request("PostgreSQL requires a scalar JSON value."));
            }
            postgres(req)
        }
        Some(MONGO_IMAGE) => mongo(req)?,
        _ => return Err(AppError::bad_request("This image is not an approved Nexus preset.")),
    };
    let reply = tokio::time::timeout(Duration::from_secs(12), execute(d, &id, cmd, input, user)).await;
    let value = reply.ok().and_then(Result::ok).ok_or_else(|| {
        AppError::bad_request(
            "Database request failed. Check the account, its grants and the preset; large results are limited.",
        )
    })?;
    if let Some(reason) = value.get("database_error").and_then(Value::as_str) {
        let message = match reason {
            "input" => "The MongoDB client could not read its request.",
            "connect" => "Could not connect to MongoDB.",
            "auth" => "MongoDB did not accept the database account.",
            "grants" => "MongoDB requires a limited role for this database.",
            _ => "MongoDB could not complete the request.",
        };
        return Err(AppError::bad_request(message));
    }
    if value.get("conflict").and_then(Value::as_bool) == Some(true) {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "The field changed, is missing or is not editable. Reload and try again.",
        ));
    }
    let mut private = HeaderMap::new();
    private.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    Ok((private, Json(value)))
}

async fn execute(d: &Docker, id: &str, cmd: Vec<String>, input: String, user: &'static str) -> anyhow::Result<Value> {
    let exec = d
        .create_exec(
            id,
            ExecConfig {
                cmd: Some(cmd),
                user: Some(user.into()),
                attach_stdin: Some(true),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                tty: Some(false),
                ..Default::default()
            },
        )
        .await?;
    let StartExecResults::Attached {
        mut output,
        input: mut sink,
    } = d
        .start_exec(
            &exec.id,
            Some(StartExecOptions {
                detach: false,
                tty: false,
                output_capacity: Some(OUTPUT_LIMIT),
            }),
        )
        .await?
    else {
        bail!("no attached stream")
    };
    let send = async {
        sink.write_all(input.as_bytes()).await?;
        sink.shutdown().await?;
        anyhow::Ok(())
    };
    let read = async {
        let mut bytes = Vec::new();
        let mut total = 0usize;
        while let Some(frame) = output.next().await {
            let frame = frame?;
            total += frame.as_ref().len();
            if total > OUTPUT_LIMIT {
                bail!("database result too large");
            }
            if let LogOutput::StdOut { message } = frame {
                bytes.extend_from_slice(&message);
            }
        }
        anyhow::Ok(bytes)
    };
    let (_, bytes) = tokio::try_join!(send, read)?;
    if d.inspect_exec(&exec.id).await?.exit_code != Some(0) {
        bail!("database client failed");
    }
    serde_json::from_slice(&bytes).context("invalid database result")
}

fn lit(s: &str) -> String {
    format!(
        "pg_catalog.convert_from(pg_catalog.decode('{}','hex'),'UTF8')",
        hex::encode(s)
    )
}
fn pg_json(s: &str) -> String {
    format!("({})::jsonb", lit(s))
}

fn postgres(req: Request) -> (Vec<String>, String, &'static str) {
    // All interpolated identifiers passed ident(); every value goes through hex -> UTF8 on the server.
    let prefix = format!(
        "{}\nBEGIN {};\nSET LOCAL statement_timeout='3500ms'; SET LOCAL lock_timeout='1200ms'; SET LOCAL search_path=pg_catalog;\n        DO $$ BEGIN IF EXISTS (SELECT FROM pg_roles WHERE rolname=session_user AND (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls))         OR pg_has_role(session_user,'pg_read_all_data','MEMBER') OR pg_has_role(session_user,'pg_write_all_data','MEMBER') THEN RAISE EXCEPTION 'limited account required'; END IF; END $$;\n",
        req.password,
        if matches!(&req.operation, Operation::Update { .. }) {
            "READ WRITE"
        } else {
            "READ ONLY"
        }
    );
    let target = |schema: &str, table: &str| format!(r#""{schema}"."{table}""#);
    let pk = |schema: &str, table: &str| {
        format!(
            "SELECT a.attname::text FROM pg_index i JOIN pg_class c ON c.oid=i.indrelid JOIN pg_namespace n ON n.oid=c.relnamespace JOIN pg_attribute a ON a.attrelid=c.oid AND a.attnum=i.indkey[0] WHERE i.indisprimary AND i.indnkeyatts=1 AND c.relkind='r' AND n.nspname={} AND c.relname={}",
            lit(schema),
            lit(table)
        )
    };
    let sql = match req.operation {
        Operation::List => "SELECT jsonb_build_object('objects',coalesce(jsonb_agg(q),'[]')) FROM (SELECT n.nspname::text AS schema, c.relname::text AS name FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE c.relkind='r' AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' AND has_schema_privilege(n.oid,'USAGE') AND has_table_privilege(c.oid,'SELECT') ORDER BY 1,2 LIMIT 200) q;".into(),
        Operation::Rows {schema,table,offset} => {
            let relation = target(&schema,&table);
            let pk_sql = pk(&schema,&table);
            format!("WITH p AS ({pk_sql}), r AS (SELECT to_jsonb(t) AS row FROM {relation} t ORDER BY to_jsonb(t)->(SELECT attname FROM p) LIMIT {PAGE} OFFSET {offset}), rows AS (SELECT jsonb_build_object('key',(SELECT attname FROM p),'id',(row->(SELECT attname FROM p))::text,'fields',(SELECT jsonb_object_agg(k,v::text) FROM jsonb_each(row) AS j(k,v))) AS row FROM r) SELECT jsonb_build_object('rows',coalesce(jsonb_agg(row),'[]')) FROM rows;")
        }
        Operation::Update {schema,table,key,field,id,before,after} => {
            let relation=target(&schema,&table);
            let pk_sql=pk(&schema,&table);
            let column=lit(&field);
            let key_text=lit(&key);
            let id=pg_json(&id);
            let before=pg_json(&before);
            let after=pg_json(&after);
            format!(r#"WITH edited AS (UPDATE {relation} AS t SET "{field}"=(jsonb_populate_record(NULL::{relation},jsonb_build_object({column},{after})))."{field}"
                WHERE ({pk_sql})={key_text} AND to_jsonb(t)->{key_text}={id} AND to_jsonb(t)->{column}={before} RETURNING 1)
                SELECT jsonb_build_object('conflict',NOT EXISTS(SELECT FROM edited));"#)
        }
    };
    let argv = ["timeout","9","/bin/sh","-eu","-c","IFS= read -r PGPASSWORD; export PGPASSWORD PGCONNECT_TIMEOUT=3; exec psql -X -qwAt -v ON_ERROR_STOP=1 -h 127.0.0.1 -U \"$1\" -d \"$2\"","nexus-db",&req.username,&req.database].into_iter().map(str::to_owned).collect();
    (argv, format!("{prefix}{sql}\nCOMMIT;\n"), "postgres")
}

fn mongo(req: Request) -> AppResult<(Vec<String>, String, &'static str)> {
    let op = match req.operation {
        Operation::List => json!({"kind":"list"}),
        Operation::Rows { schema, table, offset } if schema == req.database => {
            json!({"kind":"rows","table":table,"offset":offset,"limit":PAGE})
        }
        Operation::Update {
            schema,
            table,
            key,
            field,
            id,
            before,
            after,
        } if schema == req.database && key == "_id" => {
            json!({"kind":"update","table":table,"field":field,"id":id,"before":before,"after":after})
        }
        _ => {
            return Err(AppError::bad_request(
                "Select a collection in the connected application database.",
            ));
        }
    };
    let data = json!({"username":req.username,"password":req.password,"database":req.database,"op":op});
    let input = serde_json::to_string(&data).map_err(|_| AppError::bad_request("Invalid data."))?;
    let argv = [
        "timeout",
        "9",
        "env",
        "HOME=/tmp",
        "DO_NOT_TRACK=1",
        "mongosh",
        "--nodb",
        "--norc",
        "--quiet",
        "--eval",
        include_str!("database_browser_mongo.js"),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    Ok((argv, input, "mongodb"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_identifiers_and_edit_scope() {
        assert!(ident("public"));
        assert!(!ident("a.b") && !ident("dash-x") && !ident("quote\"me"));
        assert!(scalar("42") && scalar(r#"{"$numberLong":"9223372036854775807"}"#));
        assert!(!scalar(r#"{"other":"object"}"#) && !scalar("[1]"));
        let request = |field: &str| Request {
            username: "limited_user".into(),
            password: "fixture".into(),
            database: "app".into(),
            operation: Operation::Update {
                schema: "public".into(),
                table: "notes".into(),
                key: "id".into(),
                field: field.into(),
                id: "1".into(),
                before: "1".into(),
                after: "2".into(),
            },
        };
        assert!(credential_and_scope(&request("title")).is_ok());
        assert!(credential_and_scope(&request("id")).is_err());
        let mut admin = request("title");
        admin.username = "nexus_admin".into();
        assert!(credential_and_scope(&admin).is_err());
    }
    #[test]
    fn secure_origin_requires_tls_or_actual_loopback() {
        for (origin, ok) in [
            ("https://nexus.example", true),
            ("http://127.0.0.1:8790", true),
            ("http://localhost:8790", true),
            ("http://192.168.1.1:8790", false),
            ("http://localhost.example", false),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::ORIGIN, origin.parse().unwrap());
            assert_eq!(is_secure_origin(&headers), ok);
        }
    }
}
