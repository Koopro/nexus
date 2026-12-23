//! Web push: messages to phones and browsers that signed up on the account page, without an
//! extra app or account. Hub only.
//!
//! The browser maker's push service (Google, Mozilla, Apple, Microsoft) carries the message but
//! can't read it: the text is encrypted for the one browser it goes to (RFC 8291). The hub signs
//! each delivery with its own key (RFC 8292). Key and devices are in `data_dir/push.json` (0600).

use std::{path::PathBuf, time::Duration};

use anyhow::{Context, anyhow, ensure};
use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey},
    hmac, rand,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{
    AppState,
    accounts::me,
    auth::Principal,
    error::{AppError, AppResult},
    monitor::{
        api::{new_id, store_notifier},
        model::Notifier,
        notify::{Alert, Channel, Event},
        now,
    },
    users::Role,
};

const MAX_PER_USER: usize = 10;
/// The services accept 4096 bytes in all; the text is cut well before that.
const MAX_TEXT: usize = 2000;
/// How long a service keeps a message for a phone that is off.
const TTL: &str = "86400";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Device {
    id: String,
    user: String,
    /// "Chrome, Android", as the browser described itself.
    name: String,
    endpoint: String,
    p256dh: String,
    auth: String,
    created: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    /// PKCS#8 of the hub's signing key, made on first use.
    #[serde(default)]
    key: String,
    #[serde(default)]
    devices: Vec<Device>,
}

pub struct Push {
    path: PathBuf,
    data: Mutex<Data>,
}

impl Push {
    pub fn load(data_dir: &std::path::Path) -> anyhow::Result<Self> {
        let path = data_dir.join("push.json");
        let data = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            data: Mutex::new(data),
        })
    }

    async fn save(&self, data: &Data) -> anyhow::Result<()> {
        crate::manage::write_private(&self.path, &serde_json::to_vec_pretty(data)?).await
    }

    /// The signing key, made and stored when first needed.
    async fn key(&self, data: &mut Data) -> anyhow::Result<EcdsaKeyPair> {
        if data.key.is_empty() {
            let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rand::SystemRandom::new())
                .map_err(|_| anyhow!("could not make a key"))?;
            data.key = B64.encode(doc.as_ref());
            self.save(data).await?;
        }
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &B64.decode(&data.key)?)
            .map_err(|_| anyhow!("the push key in push.json is damaged"))
    }
}

/// Only the browsers' own push services: a subscription is an address the hub posts to, so
/// anything else could aim it at the local network.
fn valid_endpoint(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else { return false };
    let host = u.host_str().unwrap_or_default();
    url.len() <= 1024
        && u.scheme() == "https"
        && u.port().is_none()
        && u.username().is_empty()
        && (host == "fcm.googleapis.com"
            || [".push.services.mozilla.com", ".push.apple.com", ".notify.windows.com"]
                .iter()
                .any(|h| host.ends_with(h)))
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut c = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, key));
    for p in parts {
        c.update(p);
    }
    c.sign().as_ref().to_vec()
}

/// RFC 8291: `text` for one browser, as an `aes128gcm` body.
fn encrypt(text: &[u8], p256dh: &[u8], auth: &[u8], own: &PrivateKey, salt: &[u8; 16]) -> anyhow::Result<Vec<u8>> {
    let public = own.compute_public_key().map_err(|_| anyhow!("no public key"))?;
    let public: &[u8] = public.as_ref();
    let shared = agreement::agree(
        own,
        UnparsedPublicKey::new(&ECDH_P256, p256dh),
        anyhow!("the browser's key is not valid"),
        |s| Ok(s.to_vec()),
    )?;
    // HKDF with one block of output each time is two plain HMACs.
    let ikm = mac(&mac(auth, &[&shared]), &[b"WebPush: info\0", p256dh, public, &[1]]);
    let prk = mac(salt, &[&ikm]);
    let cek = mac(&prk, &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = mac(&prk, &[b"Content-Encoding: nonce\0", &[1]]);
    let key = UnboundKey::new(&AES_128_GCM, &cek[..16]).map_err(|_| anyhow!("bad key"))?;
    let nonce = Nonce::try_assume_unique_for_key(&nonce[..12]).map_err(|_| anyhow!("bad nonce"))?;
    // 2 marks the last (and only) record.
    let mut body = [text, &[2]].concat();
    LessSafeKey::new(key)
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut body)
        .map_err(|_| anyhow!("encryption failed"))?;
    let mut out = salt.to_vec();
    out.extend(4096u32.to_be_bytes());
    out.push(public.len() as u8);
    out.extend(public);
    out.extend(body);
    Ok(out)
}

/// RFC 8292: proves to the push service that the message is from the hub the browser signed up
/// with.
fn authorization(key: &EcdsaKeyPair, endpoint: &str, t: i64) -> anyhow::Result<String> {
    let origin = reqwest::Url::parse(endpoint)?.origin().ascii_serialization();
    let claims = json!({ "aud": origin, "exp": t + 12 * 3600, "sub": "https://github.com/koopro/nexus" });
    let head = B64.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
    let signed = format!("{head}.{}", B64.encode(claims.to_string()));
    let sig = key
        .sign(&rand::SystemRandom::new(), signed.as_bytes())
        .map_err(|_| anyhow!("signing failed"))?;
    Ok(format!(
        "vapid t={signed}.{}, k={}",
        B64.encode(sig.as_ref()),
        B64.encode(key.public_key().as_ref())
    ))
}

/// What the service worker shows, and the page a tap opens.
fn payload(a: &Alert) -> Vec<u8> {
    let url = match a.kind {
        "device" => "/alerts",
        "backup" => "/backups",
        "ups" => "/ups",
        "container-update" | "report" | "test" => "/",
        _ => "/monitors",
    };
    let mut body: String = a.body().chars().take(MAX_TEXT).collect();
    while body.len() > MAX_TEXT {
        body.pop();
    }
    let title: String = a.title().chars().take(120).collect();
    // The same tag replaces "down" with "up again" instead of stacking them.
    let tag = if a.monitor_id.is_empty() || a.kind == "device" {
        ""
    } else {
        &a.monitor_id
    };
    json!({ "title": title, "body": body, "url": url, "tag": tag })
        .to_string()
        .into_bytes()
}

enum Sent {
    Ok,
    /// The browser signed off or was reset.
    Gone,
}

async fn deliver(
    http: &reqwest::Client,
    key: &EcdsaKeyPair,
    d: &Device,
    text: &[u8],
    urgent: bool,
) -> anyhow::Result<Sent> {
    ensure!(valid_endpoint(&d.endpoint), "not a push service");
    let mut salt = [0u8; 16];
    rand::fill(&mut salt).ok().context("no random numbers")?;
    let own = PrivateKey::generate(&ECDH_P256).map_err(|_| anyhow!("could not make a key"))?;
    let body = encrypt(text, &B64.decode(&d.p256dh)?, &B64.decode(&d.auth)?, &own, &salt)?;
    let res = http
        .post(&d.endpoint)
        .header("Authorization", authorization(key, &d.endpoint, now())?)
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("TTL", TTL)
        .header("Urgency", if urgent { "high" } else { "normal" })
        .timeout(Duration::from_secs(20))
        .body(body)
        .send()
        .await
        .map_err(|_| anyhow!("the push service can't be reached"))?;
    match res.status().as_u16() {
        404 | 410 => Ok(Sent::Gone),
        s if (200..300).contains(&s) => Ok(Sent::Ok),
        s => Err(anyhow!("the push service answered {s}")),
    }
}

/// To every device of every account that is still active, or only to the devices in `only`.
pub async fn send(st: &AppState, alert: &Alert, only: Option<&str>) -> Result<(), String> {
    let (key, devices) = {
        let mut data = st.push.data.lock().await;
        let key = st.push.key(&mut data).await.map_err(|e| format!("{e:#}"))?;
        (key, data.devices.clone())
    };
    let active = |d: &&Device| st.users.get(&d.user).is_some_and(|u| !u.disabled) && only.is_none_or(|id| id == d.id);
    let devices: Vec<&Device> = devices.iter().filter(active).collect();
    if devices.is_empty() {
        return Err(tr!(
            "No phone or browser gets messages yet. Turn it on under Account.",
            "Noch kein Handy oder Browser bekommt Nachrichten. Schalte es unter „Konto“ ein."
        ));
    }
    let text = payload(alert);
    let urgent = alert.urgent();
    let results =
        futures_util::future::join_all(devices.iter().map(|d| deliver(&st.http, &key, d, &text, urgent))).await;
    let mut gone = vec![];
    let mut errors = vec![];
    for (d, r) in devices.iter().zip(results) {
        match r {
            Ok(Sent::Ok) => {}
            Ok(Sent::Gone) => gone.push(d.id.clone()),
            Err(e) => errors.push(format!("{}: {e:#}", d.name)),
        }
    }
    if !gone.is_empty() {
        let mut data = st.push.data.lock().await;
        data.devices.retain(|d| !gone.contains(&d.id));
        let _ = st.push.save(&data).await;
    }
    // Nobody got it, so the alert must not count as delivered.
    if errors.is_empty() && gone.len() == devices.len() {
        errors.push(tr!(
            "The browser is no longer signed up. Turn messages on again under Account.",
            "Der Browser ist nicht mehr angemeldet. Schalte Nachrichten unter „Konto“ wieder ein."
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

// ---- API: everyone for their own devices ----

fn has_channel(notifiers: &[Notifier]) -> bool {
    notifiers.iter().any(|n| matches!(n.channel, Channel::Push {}))
}

/// `GET /api/push`: the key a browser signs up with, and your devices.
pub async fn get(State(st): State<AppState>, Extension(who): Extension<Principal>) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    let mut data = st.push.data.lock().await;
    let key = st.push.key(&mut data).await?;
    let devices: Vec<Value> = data
        .devices
        .iter()
        .filter(|d| d.user == u.id)
        .map(|d| json!({ "id": d.id, "name": d.name, "endpoint": d.endpoint, "created": d.created }))
        .collect();
    drop(data);
    Ok(Json(json!({
        "key": B64.encode(key.public_key().as_ref()),
        "devices": devices,
        "channel": has_channel(&st.monitoring.store.read().await.notifiers),
    })))
}

#[derive(Deserialize)]
pub struct Subscription {
    endpoint: String,
    keys: Keys,
    #[serde(default)]
    name: String,
}
#[derive(Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

/// `POST /api/push`: this browser wants messages. Sends it a first one, and for an admin sets up
/// the channel so alerts really arrive.
pub async fn add(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Json(s): Json<Subscription>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    if !valid_endpoint(&s.endpoint) {
        return Err(AppError::bad_request("This browser's push service is not supported."));
    }
    let len = |v: &str| B64.decode(v).map(|b| b.len()).unwrap_or(0);
    if len(&s.keys.p256dh) != 65 || len(&s.keys.auth) != 16 {
        return Err(AppError::bad_request("The browser sent an invalid key."));
    }
    let device = Device {
        id: new_id(),
        user: u.id.clone(),
        name: s.name.chars().filter(|c| !c.is_control()).take(80).collect(),
        endpoint: s.endpoint,
        p256dh: s.keys.p256dh,
        auth: s.keys.auth,
        created: now(),
    };
    let id = device.id.clone();
    {
        let mut data = st.push.data.lock().await;
        // Signing up again replaces the old entry, also when another account used this browser.
        data.devices.retain(|d| d.endpoint != device.endpoint);
        if data.devices.iter().filter(|d| d.user == u.id).count() >= MAX_PER_USER {
            return Err(AppError::bad_request("Remove a device you no longer use first."));
        }
        data.devices.push(device);
        st.push.save(&data).await?;
    }
    let mut channel = has_channel(&st.monitoring.store.read().await.notifiers);
    let mut created = false;
    if !channel && u.role == Role::Admin {
        connect_everything(&st).await?;
        (channel, created) = (true, true);
    }
    let hello = Alert {
        event: Event::Test,
        monitor_id: String::new(),
        monitor: String::new(),
        kind: "test",
        target: String::new(),
        message: String::new(),
        time: now(),
    };
    let error = send(&st, &hello, Some(&id)).await.err();
    Ok(Json(json!({ "channel": channel, "created": created, "error": error })))
}

/// The first device of an admin: makes the channel and picks it in every alert rule and
/// monitor, so nothing has to be set up in three more places.
async fn connect_everything(st: &AppState) -> AppResult<()> {
    let id = store_notifier(
        st,
        Notifier {
            id: String::new(),
            name: tr!("Phones and browsers", "Handys und Browser"),
            channel: Channel::Push {},
            default_on: true,
        },
    )
    .await?;
    st.alerts.add_notifier(&id).await?;
    Ok(())
}

/// `DELETE /api/push/{id}`
pub async fn remove(
    State(st): State<AppState>,
    Extension(who): Extension<Principal>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let u = me(&who)?;
    let mut data = st.push.data.lock().await;
    let before = data.devices.len();
    data.devices.retain(|d| !(d.id == id && d.user == u.id));
    if data.devices.len() == before {
        return Err(AppError::not_found("no such device"));
    }
    st.push.save(&data).await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worked example of RFC 8291, appendix A.
    #[test]
    fn encrypts_like_the_rfc() {
        let d = |s: &str| B64.decode(s).unwrap();
        let own = PrivateKey::from_private_key(&ECDH_P256, &d("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        let out = encrypt(
            b"When I grow up, I want to be a watermelon",
            &d("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
            &d("BTBZMqHH6r4Tts7J_aSIgg"),
            &own,
            &d("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap(),
        )
        .unwrap();
        assert_eq!(
            B64.encode(out),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn signs_for_the_service_only() {
        use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as Verify};
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rand::SystemRandom::new()).unwrap();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, doc.as_ref()).unwrap();
        let h = authorization(&key, "https://fcm.googleapis.com/fcm/send/abc", 1000).unwrap();
        let token = h.strip_prefix("vapid t=").unwrap().split(", k=").next().unwrap();
        let (signed, sig) = token.rsplit_once('.').unwrap();
        let claims: Value = serde_json::from_slice(&B64.decode(signed.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        Verify::new(&ECDSA_P256_SHA256_FIXED, key.public_key().as_ref())
            .verify(signed.as_bytes(), &B64.decode(sig).unwrap())
            .unwrap();
    }

    #[test]
    fn only_real_push_services() {
        for ok in [
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://web.push.apple.com/abc",
            "https://wns2-am3p.notify.windows.com/w/?token=x",
        ] {
            assert!(valid_endpoint(ok), "{ok}");
        }
        for bad in [
            "http://fcm.googleapis.com/x",
            "https://192.168.1.1/x",
            "https://fcm.googleapis.com.evil.example/x",
            "https://evilpush.apple.com/x",
            "https://fcm.googleapis.com:8443/x",
            "https://a@fcm.googleapis.com/x",
        ] {
            assert!(!valid_endpoint(bad), "{bad}");
        }
    }

    #[test]
    fn payload_fits() {
        let a = Alert {
            event: Event::Down,
            monitor_id: "m1".into(),
            monitor: "Web".into(),
            kind: "http",
            target: "https://x".into(),
            message: "ä€".repeat(4000),
            time: 0,
        };
        let p = payload(&a);
        assert!(p.len() < 3500);
        let v: Value = serde_json::from_slice(&p).unwrap();
        assert_eq!((v["url"].as_str(), v["tag"].as_str()), (Some("/monitors"), Some("m1")));
    }
}
