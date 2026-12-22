//! The plugin package format (`api: 1`): a JSON file that describes how Nexus talks to one
//! app. It holds no code. Nexus only ever sends the requests a package spells out, to the one
//! address an admin connected, and only the actions an admin approved. See docs/plugins.md.

use std::collections::{BTreeMap, HashSet};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;

pub const API_VERSION: u32 = 1;
pub const MAX_PACKAGE: usize = 128 * 1024;

/// A label in one language, or per language (`{"en": "...", "de": "..."}`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Text {
    One(String),
    Many(BTreeMap<String, String>),
}

// By hand instead of `untagged`: serde's untagged and internally tagged enums buffer every
// value and compile each nested type twice. These visitors read the JSON once.
impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Text;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string or an object of strings per language")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Text, E> {
                Ok(Text::One(v.to_owned()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Text, A::Error> {
                let mut out = BTreeMap::new();
                while let Some((k, v)) = m.next_entry::<String, String>()? {
                    out.insert(k, v);
                }
                Ok(Text::Many(out))
            }
        }
        d.deserialize_any(V)
    }
}

/// `items` is a list of fields in `stats` and a pointer in `table` and `counts`.
enum Items {
    Pointer(String),
    Fields(Vec<Field>),
}

impl<'de> Deserialize<'de> for Items {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Items;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON pointer or a list of fields")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Items, E> {
                Ok(Items::Pointer(v.to_owned()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<Items, A::Error> {
                let mut out = Vec::new();
                while let Some(f) = s.next_element::<Field>()? {
                    out.push(f);
                }
                Ok(Items::Fields(out))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Stats,
    Table,
    Counts,
    Log,
    Buttons,
    Form,
}

/// The JSON shape of a block: one flat object, checked per `type` when it becomes a [`Block`].
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBlock {
    #[serde(rename = "type")]
    kind: Kind,
    title: Option<Text>,
    get: Option<String>,
    items: Option<Items>,
    filter: Option<Vec<Filter>>,
    columns: Option<Vec<Field>>,
    row_actions: Option<Vec<RowAction>>,
    empty: Option<Text>,
    group: Option<String>,
    total: Option<Text>,
    labels: Option<BTreeMap<String, Text>>,
    actions: Option<Vec<String>>,
    form: Option<String>,
    lines: Option<u16>,
}

impl TryFrom<RawBlock> for Block {
    type Error = String;
    fn try_from(r: RawBlock) -> Result<Block, String> {
        let need = |o: Option<String>, k: &str| o.ok_or(format!("block: missing {k}"));
        let pointer = |o: Option<Items>| match o {
            None => Ok(String::new()),
            Some(Items::Pointer(p)) => Ok(p),
            Some(Items::Fields(_)) => Err("block: items is a JSON pointer here".to_owned()),
        };
        // Keys that the block's type doesn't have are refused, as with any unknown key.
        let only = |allowed: &[&str]| -> Result<(), String> {
            let given = [
                ("title", r.title.is_some()),
                ("get", r.get.is_some()),
                ("items", r.items.is_some()),
                ("filter", r.filter.is_some()),
                ("columns", r.columns.is_some()),
                ("row_actions", r.row_actions.is_some()),
                ("empty", r.empty.is_some()),
                ("group", r.group.is_some()),
                ("total", r.total.is_some()),
                ("labels", r.labels.is_some()),
                ("actions", r.actions.is_some()),
                ("form", r.form.is_some()),
                ("lines", r.lines.is_some()),
            ];
            match given.iter().find(|(k, set)| *set && !allowed.contains(k)) {
                Some((k, _)) => Err(format!("block: unknown field `{k}` for this type")),
                None => Ok(()),
            }
        };
        Ok(match r.kind {
            Kind::Stats => {
                only(&["title", "get", "items"])?;
                let Some(Items::Fields(items)) = r.items else {
                    return Err("stats: items must be a list of fields".into());
                };
                Block::Stats {
                    title: r.title,
                    get: need(r.get, "get")?,
                    items,
                }
            }
            Kind::Table => {
                only(&["title", "get", "items", "filter", "columns", "row_actions", "empty"])?;
                Block::Table {
                    title: r.title,
                    get: need(r.get, "get")?,
                    items: pointer(r.items)?,
                    filter: r.filter.unwrap_or_default(),
                    columns: r.columns.ok_or("table: missing columns")?,
                    row_actions: r.row_actions.unwrap_or_default(),
                    empty: r.empty,
                }
            }
            Kind::Counts => {
                only(&["title", "get", "items", "filter", "group", "total", "labels"])?;
                Block::Counts {
                    title: r.title,
                    get: need(r.get, "get")?,
                    items: pointer(r.items)?,
                    filter: r.filter.unwrap_or_default(),
                    group: need(r.group, "group")?,
                    total: r.total.ok_or("counts: missing total")?,
                    labels: r.labels.unwrap_or_default(),
                }
            }
            Kind::Log => {
                only(&["title", "get", "lines"])?;
                Block::Log {
                    title: r.title,
                    get: need(r.get, "get")?,
                    lines: r.lines.unwrap_or(100),
                }
            }
            Kind::Buttons => {
                only(&["actions"])?;
                Block::Buttons {
                    actions: r.actions.ok_or("buttons: missing actions")?,
                }
            }
            Kind::Form => {
                only(&["form"])?;
                Block::Form {
                    form: need(r.form, "form")?,
                }
            }
        })
    }
}

impl Text {
    fn check(&self, max: usize, what: &str) -> Result<(), String> {
        let ok = |s: &String| s.chars().count() <= max && !s.chars().any(|c| c.is_control());
        let all = match self {
            Text::One(s) => ok(s) && !s.trim().is_empty(),
            Text::Many(m) => {
                !m.is_empty()
                    && m.len() <= 10
                    && m.iter()
                        .all(|(k, v)| k.len() <= 5 && k.bytes().all(|b| b.is_ascii_lowercase()) && ok(v))
            }
        };
        if all {
            Ok(())
        } else {
            Err(format!("{what}: empty, too long (max {max}) or control characters"))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: u32,
    #[serde(default)]
    pub description: Option<Text>,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub homepage: String,
    /// Lucide icon name for the panel.
    #[serde(default)]
    pub icon: String,
    pub connection: Connection,
    #[serde(default)]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub actions: BTreeMap<String, Action>,
    #[serde(default)]
    pub forms: BTreeMap<String, Form>,
    /// A few values that say how the app is doing: the tile on the start page and alerts.
    #[serde(default)]
    pub summary: Vec<Summary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub label: Text,
    pub get: String,
    /// JSON pointer to the value. With `items`, unused: the value is how many items match.
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub format: Format,
    /// Pointer to a list to count (`""`: the answer itself).
    #[serde(default)]
    pub items: Option<String>,
    #[serde(default)]
    pub filter: Vec<Filter>,
    /// A problem when the value equals this...
    #[serde(default)]
    pub alert_if: Option<Value>,
    /// ...or is a number above this.
    #[serde(default)]
    pub alert_above: Option<f64>,
    /// What the alert says; the label when missing.
    #[serde(default)]
    pub alert: Option<Text>,
}

impl Summary {
    /// The value to show, and whether it is a problem (None: never one).
    pub fn read(&self, answer: &Value) -> (Value, Option<bool>) {
        let v = match &self.items {
            Some(p) => answer.pointer(p).and_then(Value::as_array).map_or(Value::Null, |l| {
                Value::from(l.iter().filter(|r| self.filter.iter().all(|f| f.keep(r))).count())
            }),
            None => answer.pointer(&self.field).cloned().unwrap_or(Value::Null),
        };
        let watched = self.alert_if.is_some() || self.alert_above.is_some();
        let bad =
            self.alert_if.as_ref() == Some(&v) || self.alert_above.is_some_and(|m| v.as_f64().is_some_and(|n| n > m));
        (v, watched.then_some(bad))
    }

    fn check(&self) -> Result<(), String> {
        self.label.check(60, "summary label")?;
        if let Some(a) = &self.alert {
            a.check(120, "summary alert")?;
        }
        let pointers = pointer_ok(&self.field) && self.items.as_deref().is_none_or(pointer_ok);
        if !pointers || self.filter.len() > 5 || !self.filter.iter().all(|f| pointer_ok(&f.field)) {
            return Err("summary: bad field, items or filter".into());
        }
        // Either one value or a count, so a mistake doesn't show up as an empty tile.
        if self.items.is_some() != self.field.is_empty() || (self.items.is_none() && !self.filter.is_empty()) {
            return Err("summary: give a field, or items with filters".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    /// Port the app usually listens on, shown as a hint.
    #[serde(default)]
    pub default_port: Option<u16>,
    pub auth: Auth,
    /// GET path that must answer 200 for a connection to be saved.
    pub test: String,
    /// A WebSocket API Nexus knows, for `ws:` reads and `WS` requests. Only `home-assistant`.
    #[serde(default)]
    pub protocol: Option<Protocol>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    /// `/api/websocket`: `auth` with the token, then one command, one `result`.
    HomeAssistant,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Auth {
    /// `Authorization` or an `X-...` header.
    pub header: String,
    /// Header value with `{secret}` where the token goes, e.g. `Bearer {secret}`.
    pub value: String,
    pub label: Text,
    #[serde(default)]
    pub help: Option<Text>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub id: String,
    pub title: Text,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase", try_from = "RawBlock")]
pub enum Block {
    /// Values of one GET answer as tiles.
    Stats {
        #[serde(default)]
        title: Option<Text>,
        get: String,
        items: Vec<Field>,
    },
    /// A list from a GET answer, one row per item, with buttons per row.
    Table {
        #[serde(default)]
        title: Option<Text>,
        get: String,
        /// Pointer to the array inside the answer; the answer itself when empty.
        #[serde(default)]
        items: String,
        #[serde(default)]
        filter: Vec<Filter>,
        columns: Vec<Field>,
        #[serde(default)]
        row_actions: Vec<RowAction>,
        #[serde(default)]
        empty: Option<Text>,
    },
    /// Counts of the items of a list, by the value of one field. Only counts leave the hub.
    Counts {
        #[serde(default)]
        title: Option<Text>,
        get: String,
        #[serde(default)]
        items: String,
        #[serde(default)]
        filter: Vec<Filter>,
        group: String,
        total: Text,
        #[serde(default)]
        labels: BTreeMap<String, Text>,
    },
    /// The last lines of a text answer, such as a log.
    Log {
        #[serde(default)]
        title: Option<Text>,
        get: String,
        lines: u16,
    },
    /// Buttons for actions without a row.
    Buttons { actions: Vec<String> },
    /// A link to a settings form.
    Form { form: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub label: Text,
    /// JSON pointer into the item, e.g. `/Version`.
    pub field: String,
    #[serde(default)]
    pub format: Format,
    /// Shown as a warning when the value equals this.
    #[serde(default)]
    pub warn_if: Option<Value>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Text,
    Number,
    Bool,
    Bytes,
    Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub field: String,
    #[serde(default)]
    pub equals: Option<Value>,
    #[serde(default)]
    pub exists: Option<bool>,
    #[serde(default)]
    pub prefix: Option<String>,
}

impl Filter {
    pub fn keep(&self, item: &Value) -> bool {
        let v = item.pointer(&self.field).filter(|v| !v.is_null());
        self.exists.is_none_or(|e| v.is_some() == e)
            && self.equals.as_ref().is_none_or(|x| v == Some(x))
            && self
                .prefix
                .as_ref()
                .is_none_or(|p| v.and_then(Value::as_str).is_some_and(|s| s.starts_with(p.as_str())))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RowAction {
    pub action: String,
    /// Parameter name -> pointer into the row it is taken from.
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// Operators and admins.
    Change,
    /// Admins only, always asks first.
    Admin,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub label: Text,
    pub risk: Risk,
    #[serde(default)]
    pub confirm: Option<Text>,
    #[serde(default)]
    pub icon: String,
    pub request: Request,
    /// Values the request needs, checked against their kind before anything is sent.
    #[serde(default)]
    pub params: BTreeMap<String, Param>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub method: Method,
    /// Path below the connection's address; `{name}` inserts a checked parameter.
    pub path: String,
    /// JSON body; a string that is exactly `{name}` becomes the parameter's value.
    #[serde(default)]
    pub body: Option<Value>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Post,
    Put,
    Delete,
    /// One command over the connection's WebSocket protocol: `path` is its `type`, `body` the
    /// other fields.
    Ws,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub kind: ParamKind,
    /// A person types it (shown as a field); otherwise it comes from a row.
    #[serde(default)]
    pub label: Option<Text>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub max_len: Option<usize>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// Letters, digits, `-` and `_` (ids, GUIDs).
    Id,
    /// Home Assistant style `domain.object_id`.
    EntityId,
    Number,
    Bool,
    /// Free text without control characters (messages); never allowed in a path.
    Text,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub title: Text,
    #[serde(default)]
    pub help: Option<Text>,
    /// GET path whose answer the form shows and edits.
    pub load: String,
    /// Where the edited object goes back, whole.
    pub save: Request,
    pub fields: Vec<FormField>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FormField {
    pub field: String,
    pub label: Text,
    #[serde(rename = "type")]
    pub kind: FieldKind,
    #[serde(default)]
    pub help: Option<Text>,
    #[serde(default)]
    pub options: Vec<Choice>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Bool,
    Number,
    Text,
    Select,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: Value,
    pub label: Text,
}

pub fn valid_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

fn pointer_ok(p: &str) -> bool {
    p.len() <= 200 && (p.is_empty() || p.starts_with('/')) && !p.chars().any(char::is_control)
}

/// Names of the `{params}` in a path.
pub fn placeholders(path: &str) -> Vec<&str> {
    path.split('{')
        .skip(1)
        .filter_map(|s| s.split_once('}').map(|(n, _)| n))
        .collect()
}

/// A path below the connection's address: `/` then plain segments, optional `{param}`s.
fn path_ok(p: &str) -> bool {
    p.starts_with('/')
        && p.len() <= 300
        && !p.contains("..")
        && !p.contains("//")
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.{}=&?,".contains(&b))
}

fn get_ok(p: &str) -> Result<(), String> {
    if path_ok(p) && placeholders(p).is_empty() {
        Ok(())
    } else {
        Err(format!("{p}: not a fixed path"))
    }
}

/// A WebSocket command type: `backup/info`, `config/core/update`.
fn ws_type_ok(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 80
        && t.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_/".contains(&b))
}

fn body_params(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = s.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
                out.push(n.to_owned());
            }
        }
        Value::Array(a) => a.iter().for_each(|x| body_params(x, out)),
        Value::Object(o) => o.values().for_each(|x| body_params(x, out)),
        _ => {}
    }
}

fn request_ok(r: &Request, params: &BTreeMap<String, Param>, ws: bool, what: &str) -> Result<(), String> {
    if r.method == Method::Ws {
        if !ws {
            return Err(format!("{what}: WS needs a connection protocol"));
        }
        if !ws_type_ok(&r.path) {
            return Err(format!("{what}: bad command type {}", r.path));
        }
        // The body holds the command's other fields; Nexus sets `id` and `type` itself.
        match &r.body {
            None => {}
            Some(Value::Object(o)) if !o.contains_key("id") && !o.contains_key("type") => {}
            Some(_) => return Err(format!("{what}: a WS body is an object without id and type")),
        }
    } else if !path_ok(&r.path) {
        return Err(format!("{what}: bad path {}", r.path));
    }
    let mut used: Vec<String> = placeholders(&r.path).into_iter().map(str::to_owned).collect();
    for p in &used {
        let kind = params
            .get(p)
            .map(|p| p.kind)
            .ok_or(format!("{what}: no parameter {p}"))?;
        if !matches!(kind, ParamKind::Id | ParamKind::EntityId | ParamKind::Number) {
            return Err(format!("{what}: parameter {p} can't go into a path"));
        }
    }
    if let Some(b) = &r.body {
        if serde_json::to_vec(b).map_or(0, |v| v.len()) > 4096 {
            return Err(format!("{what}: body template too large"));
        }
        body_params(b, &mut used);
    }
    for u in &used {
        if !params.contains_key(u) {
            return Err(format!("{what}: no parameter {u}"));
        }
    }
    for k in params.keys() {
        if !used.contains(k) {
            return Err(format!("{what}: parameter {k} is not used"));
        }
    }
    Ok(())
}

impl Package {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PACKAGE {
            return Err("The package is larger than 128 KB.".into());
        }
        let p: Package = serde_json::from_slice(bytes).map_err(|e| format!("Package: {e}"))?;
        p.check()?;
        Ok(p)
    }

    fn check(&self) -> Result<(), String> {
        if self.api != API_VERSION {
            return Err(format!(
                "The package is written for plugin format {}, this Nexus reads {API_VERSION}.",
                self.api
            ));
        }
        if !valid_id(&self.id) {
            return Err("id: 1-40 lowercase letters, digits, - and _".into());
        }
        Text::One(self.name.clone()).check(60, "name")?;
        Text::One(self.version.clone()).check(32, "version")?;
        if let Some(d) = &self.description {
            d.check(500, "description")?;
        }
        if self.author.chars().count() > 100 {
            return Err("author too long".into());
        }
        if !self.homepage.is_empty() && !self.homepage.starts_with("https://") {
            return Err("homepage must be an https link".into());
        }
        if self.icon.len() > 40
            || !self
                .icon
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("icon: a Lucide icon name".into());
        }
        let a = &self.connection.auth;
        let header = a.header.to_ascii_lowercase();
        if !(header == "authorization"
            || (header.starts_with("x-")
                && header.len() <= 40
                && header.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')))
        {
            return Err("auth.header: Authorization or an X- header".into());
        }
        if a.value.matches("{secret}").count() != 1 || a.value.len() > 300 || a.value.chars().any(|c| c.is_control()) {
            return Err("auth.value: must contain {secret} once".into());
        }
        a.label.check(60, "auth.label")?;
        get_ok(&self.connection.test)?;
        let ws = self.connection.protocol.is_some();

        if self.pages.len() > 10 || self.actions.len() > 40 || self.forms.len() > 10 {
            return Err("at most 10 pages, 40 actions and 10 forms".into());
        }
        for (id, act) in &self.actions {
            if !valid_id(id) {
                return Err(format!("action {id}: bad id"));
            }
            act.label.check(60, "action label")?;
            if let Some(c) = &act.confirm {
                c.check(200, "confirm")?;
            }
            for (name, p) in &act.params {
                if !valid_id(name) {
                    return Err(format!("action {id}: bad parameter name {name}"));
                }
                if let Some(l) = &p.label {
                    l.check(60, "parameter label")?;
                }
            }
            request_ok(&act.request, &act.params, ws, &format!("action {id}"))?;
        }
        if self.summary.len() > 6 {
            return Err("at most 6 summary values".into());
        }
        for s in &self.summary {
            self.source_ok(&s.get)?;
            s.check()?;
        }
        let mut seen = HashSet::new();
        for page in &self.pages {
            if !valid_id(&page.id) || !seen.insert(&page.id) {
                return Err(format!("page {}: bad or repeated id", page.id));
            }
            page.title.check(40, "page title")?;
            if page.blocks.len() > 20 {
                return Err("at most 20 blocks a page".into());
            }
            for b in &page.blocks {
                self.check_block(b)?;
            }
        }
        for (id, f) in &self.forms {
            if !valid_id(id) {
                return Err(format!("form {id}: bad id"));
            }
            f.title.check(60, "form title")?;
            self.source_ok(&f.load)?;
            request_ok(&f.save, &BTreeMap::new(), ws, &format!("form {id}"))?;
            let by_ws = f.save.method == Method::Ws;
            if f.save.body.is_some() && !by_ws {
                return Err(format!("form {id}: the save request sends the edited object, no body"));
            }
            // A WS save sends only the changed fields, as top-level fields of the command.
            if by_ws && f.fields.iter().any(|x| x.field[1..].contains('/')) {
                return Err(format!("form {id}: a WS form only edits top-level fields"));
            }
            if f.fields.is_empty() || f.fields.len() > 40 {
                return Err(format!("form {id}: 1 to 40 fields"));
            }
            for fld in &f.fields {
                if !pointer_ok(&fld.field) || fld.field.is_empty() {
                    return Err(format!("form {id}: bad field {}", fld.field));
                }
                fld.label.check(80, "field label")?;
                if fld.kind == FieldKind::Select && fld.options.is_empty() {
                    return Err(format!("form {id}: select {} needs options", fld.field));
                }
            }
        }
        Ok(())
    }

    /// Where a block or form reads from: a fixed GET path, or `ws:<type>` with a protocol.
    fn source_ok(&self, s: &str) -> Result<(), String> {
        match s.strip_prefix("ws:") {
            Some(t) if self.connection.protocol.is_some() && ws_type_ok(t) => Ok(()),
            Some(_) => Err(format!("{s}: not a WS command this connection can send")),
            None => get_ok(s),
        }
    }

    fn check_block(&self, b: &Block) -> Result<(), String> {
        let fields = |fs: &[Field]| -> Result<(), String> {
            if fs.is_empty() || fs.len() > 12 {
                return Err("1 to 12 fields".into());
            }
            for f in fs {
                f.label.check(60, "label")?;
                if !pointer_ok(&f.field) {
                    return Err(format!("bad pointer {}", f.field));
                }
            }
            Ok(())
        };
        let filters = |fs: &[Filter]| fs.iter().all(|f| pointer_ok(&f.field)) && fs.len() <= 5;
        match b {
            Block::Stats { get, items, .. } => {
                self.source_ok(get)?;
                fields(items)
            }
            Block::Table {
                get,
                items,
                filter,
                columns,
                row_actions,
                ..
            } => {
                self.source_ok(get)?;
                fields(columns)?;
                if !pointer_ok(items) || !filters(filter) || row_actions.len() > 6 {
                    return Err("table: bad items, filter or too many row actions".into());
                }
                for ra in row_actions {
                    let act = self
                        .actions
                        .get(&ra.action)
                        .ok_or(format!("row action {}: no such action", ra.action))?;
                    for (k, ptr) in &ra.params {
                        if !act.params.contains_key(k) || !pointer_ok(ptr) {
                            return Err(format!("row action {}: bad parameter {k}", ra.action));
                        }
                    }
                    // What the row doesn't give, a person types.
                    if act
                        .params
                        .iter()
                        .any(|(k, p)| !ra.params.contains_key(k) && p.label.is_none())
                    {
                        return Err(format!(
                            "row action {}: a parameter comes from neither the row nor a person",
                            ra.action
                        ));
                    }
                }
                Ok(())
            }
            Block::Counts {
                get,
                items,
                filter,
                group,
                total,
                labels,
                ..
            } => {
                self.source_ok(get)?;
                total.check(60, "total")?;
                if !pointer_ok(items) || !pointer_ok(group) || !filters(filter) || labels.len() > 20 {
                    return Err("counts: bad items, group or filter".into());
                }
                Ok(())
            }
            Block::Log { get, lines, .. } => {
                get_ok(get)?;
                if !(1..=500).contains(lines) {
                    return Err("log: 1 to 500 lines".into());
                }
                Ok(())
            }
            Block::Buttons { actions } => {
                for a in actions {
                    let act = self.actions.get(a).ok_or(format!("button {a}: no such action"))?;
                    if act.params.values().any(|p| p.label.is_none()) {
                        return Err(format!("button {a}: its parameters must be typed by a person"));
                    }
                }
                Ok(())
            }
            Block::Form { form } => self
                .forms
                .get(form)
                .map(|_| ())
                .ok_or(format!("form {form}: not defined")),
        }
    }
}

/// What changed between two versions of a package that an admin has to approve again.
pub fn new_rights(old: &Package, new: &Package) -> Vec<String> {
    let mut out = vec![];
    for (id, a) in &new.actions {
        match old.actions.get(id) {
            None => out.push(format!("action:{id}")),
            Some(o) if o.request != a.request || o.params != a.params || a.risk < o.risk => {
                out.push(format!("action:{id}"))
            }
            Some(_) => {}
        }
    }
    for (id, f) in &new.forms {
        match old.forms.get(id) {
            Some(o)
                if o.load == f.load
                    && o.save == f.save
                    && f.fields.iter().all(|x| o.fields.iter().any(|y| y.field == x.field)) => {}
            _ => out.push(format!("form:{id}")),
        }
    }
    if old.connection.auth != new.connection.auth {
        out.push("auth".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "api": 1,
            "connection": { "auth": { "header": "Authorization", "value": "Bearer {secret}", "label": "Token" }, "test": "/api/" },
            "pages": [{ "id": "main", "title": "Main", "blocks": [
                { "type": "stats", "get": "/api/info", "items": [{ "label": "Version", "field": "/version" }] },
                { "type": "table", "get": "/api/tasks", "columns": [{ "label": "Name", "field": "/name" }],
                  "row_actions": [{ "action": "run", "params": { "id": "/id" } }] },
                { "type": "buttons", "actions": ["restart"] },
                { "type": "form", "form": "general" }
            ]}],
            "actions": {
                "run": { "label": "Run", "risk": "change", "request": { "method": "POST", "path": "/api/tasks/{id}/run" },
                         "params": { "id": { "kind": "id" } } },
                "restart": { "label": "Restart", "risk": "admin", "request": { "method": "POST", "path": "/api/restart" } }
            },
            "forms": { "general": { "title": "General", "load": "/api/config", "save": { "method": "POST", "path": "/api/config" },
                "fields": [{ "field": "/name", "label": "Name", "type": "text" }] } }
        })
    }

    fn parse(v: &Value) -> Result<Package, String> {
        Package::parse(v.to_string().as_bytes())
    }

    #[test]
    fn accepts_the_sample_and_the_official_packages() {
        parse(&sample()).unwrap();
        for (_, text) in super::super::official::ALL {
            Package::parse(text.as_bytes()).unwrap();
        }
        // The ones a release offers for download.
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../plugins");
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap();
            let p = Package::parse(&std::fs::read(f.path()).unwrap()).unwrap_or_else(|e| panic!("{:?}: {e}", f.path()));
            assert_eq!(format!("{}.json", p.id), f.file_name().to_string_lossy());
        }
    }

    #[test]
    fn refuses_what_could_escape() {
        type Change = Box<dyn Fn(&mut Value)>;
        let bad: Vec<Change> = vec![
            Box::new(|v| v["api"] = json!(2)),
            Box::new(|v| v["script"] = json!("alert(1)")),
            Box::new(|v| v["homepage"] = json!("javascript:alert(1)")),
            Box::new(|v| v["connection"]["auth"]["header"] = json!("Host")),
            Box::new(|v| v["connection"]["auth"]["value"] = json!("Bearer")),
            Box::new(|v| v["connection"]["test"] = json!("https://evil.example/")),
            Box::new(|v| v["actions"]["run"]["request"]["path"] = json!("/api/../../admin")),
            Box::new(|v| v["actions"]["run"]["request"]["path"] = json!("//evil.example/x")),
            Box::new(|v| v["actions"]["run"]["request"]["path"] = json!("/api/{nope}")),
            Box::new(|v| v["actions"]["run"]["params"]["id"]["kind"] = json!("text")),
            Box::new(|v| v["actions"]["run"]["request"]["method"] = json!("GET")),
            Box::new(|v| v["actions"]["run"]["params"]["extra"] = json!({ "kind": "id" })),
            Box::new(|v| v["pages"][0]["blocks"][0]["get"] = json!("/api/{id}")),
            Box::new(|v| v["pages"][0]["blocks"][1]["row_actions"][0]["action"] = json!("missing")),
            Box::new(|v| v["pages"][0]["blocks"][0]["type"] = json!("html")),
            Box::new(|v| v["pages"][0]["blocks"][0]["group"] = json!("/x")),
            Box::new(|v| v["pages"][0]["blocks"][0]["html"] = json!("<b>")),
            Box::new(|v| v["pages"][0]["blocks"][0]["items"] = json!("/x")),
            Box::new(|v| v["pages"][0]["blocks"][1]["items"] = json!([])),
            Box::new(|v| v["name"] = json!(["a"])),
            Box::new(|v| v["actions"]["restart"]["request"] = json!({ "method": "WS", "path": "backup/info" })),
            Box::new(|v| v["pages"][0]["blocks"][0]["get"] = json!("ws:backup/info")),
            Box::new(|v| v["pages"][0]["blocks"][2] = json!({ "type": "log", "get": "/api/log", "lines": 0 })),
            Box::new(|v| {
                v["connection"]["protocol"] = json!("home-assistant");
                v["actions"]["restart"]["request"] = json!({ "method": "WS", "path": "x", "body": { "type": "y" } });
            }),
            Box::new(|v| {
                v["connection"]["protocol"] = json!("home-assistant");
                v["pages"][0]["blocks"][0]["get"] = json!("ws:Bad Type");
            }),
            Box::new(|v| v["connection"]["protocol"] = json!("mqtt")),
            Box::new(|v| v["name"] = json!({ "en": 1 })),
            Box::new(|v| v["forms"]["general"]["save"]["body"] = json!({})),
            Box::new(|v| v["summary"] = json!([{ "label": "X", "get": "/a/{id}", "field": "/x" }])),
            Box::new(|v| v["summary"] = json!([{ "label": "X", "get": "/a", "field": "/x", "items": "" }])),
            Box::new(|v| v["summary"] = json!([{ "label": "X", "get": "/a" }])),
        ];
        for (i, f) in bad.iter().enumerate() {
            let mut v = sample();
            f(&mut v);
            assert!(parse(&v).is_err(), "case {i} should be refused");
        }
    }

    #[test]
    fn filters() {
        let item = json!({ "a": { "b": "light.kitchen" }, "n": null, "p": false });
        let f = |v: Value| serde_json::from_value::<Filter>(v).unwrap().keep(&item);
        assert!(f(json!({ "field": "/a/b", "prefix": "light." })));
        assert!(!f(json!({ "field": "/a/b", "prefix": "switch." })));
        assert!(f(json!({ "field": "/n", "exists": false })));
        assert!(f(json!({ "field": "/p", "equals": false })));
        assert!(!f(json!({ "field": "/missing", "exists": true })));
    }

    #[test]
    fn summary_values_and_problems() {
        let read = |v: Value, a: Value| serde_json::from_value::<Summary>(v).unwrap().read(&a);
        let restart = json!({ "label": "R", "get": "/i", "field": "/r", "alert_if": true });
        assert_eq!(read(restart.clone(), json!({ "r": true })), (json!(true), Some(true)));
        assert_eq!(
            read(restart.clone(), json!({ "r": false })),
            (json!(false), Some(false))
        );
        assert_eq!(read(restart, json!({})), (Value::Null, Some(false)));
        let failed = json!({ "label": "F", "get": "/i", "items": "/l", "alert_above": 1,
                             "filter": [{ "field": "/s", "equals": "bad" }] });
        let list = json!({ "l": [{ "s": "bad" }, { "s": "ok" }, { "s": "bad" }] });
        assert_eq!(read(failed, list.clone()), (json!(2), Some(true)));
        assert_eq!(
            read(json!({ "label": "N", "get": "/i", "items": "/l" }), list),
            (json!(3), None)
        );
    }

    #[test]
    fn new_rights_on_update() {
        let old = parse(&sample()).unwrap();
        let mut v = sample();
        v["actions"]["run"]["request"]["path"] = json!("/api/tasks/{id}/start");
        v["actions"]["stop"] =
            json!({ "label": "Stop", "risk": "change", "request": { "method": "POST", "path": "/api/stop" } });
        let new = parse(&v).unwrap();
        assert_eq!(new_rights(&old, &new), vec!["action:run", "action:stop"]);
        assert!(new_rights(&old, &old).is_empty());
    }
}
