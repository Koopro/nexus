//! Drive, RAID and ZFS health of this machine: SMART values from `smartctl` (smartmontools),
//! software RAID from `/proc/mdstat` and pools from `zpool`.
//!
//! Nothing runs in the background. A reading is taken when someone asks and kept for
//! [`KEEP`]; sleeping hard disks are not woken. What can't be read is reported as unknown,
//! never as healthy.

use std::{
    process::Output,
    time::{Duration, Instant},
};

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{process::Command, sync::Mutex};

use crate::AppState;

const KEEP: Duration = Duration::from_secs(15 * 60);
const MAX_DRIVES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    /// Still works, but shows signs of wear or is rebuilding.
    Warning,
    /// Failing, or redundancy is gone.
    Failing,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Why a status is what it is. The panel and the alert text word it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub code: String,
    #[serde(default)]
    pub n: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// "drive", "raid" or "pool".
    pub kind: String,
    /// `sda`, `md0`, `tank`.
    pub id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub serial: String,
    pub status: Status,
    #[serde(default)]
    pub reasons: Vec<Reason>,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub celsius: Option<i64>,
    #[serde(default)]
    pub hours: Option<u64>,
    /// The drive sleeps; the values are from before.
    #[serde(default)]
    pub asleep: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub time: i64,
    /// "ok", "missing" (no smartctl) or "none" (it found no drive).
    pub smart: String,
    pub items: Vec<Item>,
}

#[derive(Default)]
pub struct Health(Mutex<Option<(Instant, Report)>>);

impl Health {
    pub async fn report(&self) -> Report {
        let mut slot = self.0.lock().await;
        if let Some((at, r)) = slot.as_ref()
            && at.elapsed() < KEEP
        {
            return r.clone();
        }
        let old = slot.take().map(|(_, r)| r.items).unwrap_or_default();
        let r = read(&old).await;
        *slot = Some((Instant::now(), r.clone()));
        r
    }
}

pub async fn get(State(state): State<AppState>) -> Json<Report> {
    Json(state.health.report().await)
}

async fn run(cmd: &str, args: &[&str]) -> Option<Output> {
    let mut c = Command::new(cmd);
    c.args(args).env("LC_ALL", "C").kill_on_drop(true);
    tokio::time::timeout(Duration::from_secs(20), c.output())
        .await
        .ok()?
        .ok()
}

/// `smartctl` reports through its JSON, its exit code only repeats it.
async fn smartctl(args: &[&str]) -> Option<Value> {
    let out = match run("smartctl", args).await {
        Some(o) => o,
        // Not in the PATH of a service on some systems.
        None => run("/usr/sbin/smartctl", args).await?,
    };
    serde_json::from_slice(&out.stdout).ok()
}

async fn read(old: &[Item]) -> Report {
    let mut items = vec![];
    if let Ok(md) = tokio::fs::read_to_string("/proc/mdstat").await {
        items.extend(raids(&md));
    }
    if let Some(out) = run("zpool", &["list", "-H", "-o", "name,health"]).await
        && out.status.success()
    {
        items.extend(pools(&String::from_utf8_lossy(&out.stdout)));
    }
    let smart = match smartctl(&["--scan", "-j"]).await {
        None => "missing",
        Some(found) => {
            let found = devices(&found);
            for (path, kind) in &found {
                let mut args = vec!["-n", "standby", "-i", "-H", "-A", "-j"];
                if let Some(k) = kind {
                    args.extend(["-d", k.as_str()]);
                }
                args.push(path);
                let v = smartctl(&args).await.unwrap_or_default();
                items.push(drive(path, &v, old));
            }
            if found.is_empty() { "none" } else { "ok" }
        }
    };
    Report {
        time: crate::monitor::now(),
        smart: smart.into(),
        items,
    }
}

/// Device paths and, where smartctl needs it, the type from `smartctl --scan`.
fn devices(scan: &Value) -> Vec<(String, Option<String>)> {
    let plain = |s: &str, extra: &str| {
        !s.is_empty() && s.len() < 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    };
    scan["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let path = d["name"].as_str()?;
            if !path.strip_prefix("/dev/").is_some_and(|p| plain(p, "/_-.")) {
                return None;
            }
            // Only RAID controllers need the type; for others smartctl's own guess is better.
            let kind = d["type"].as_str().filter(|k| k.contains(',') && plain(k, ",+_-/"));
            Some((path.to_owned(), kind.map(str::to_owned)))
        })
        .take(MAX_DRIVES)
        .collect()
}

fn drive(path: &str, v: &Value, old: &[Item]) -> Item {
    let id = path.trim_start_matches("/dev/").to_owned();
    let says = |word: &str| {
        v["smartctl"]["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m["string"].as_str().is_some_and(|s| s.contains(word)))
    };
    if says("STANDBY") || says("SLEEP") {
        let mut item = old
            .iter()
            .find(|i| i.kind == "drive" && i.id == id)
            .cloned()
            .unwrap_or_else(|| Item {
                kind: "drive".into(),
                id,
                ..Default::default()
            });
        item.asleep = true;
        item.celsius = None;
        return item;
    }
    let mut item = Item {
        kind: "drive".into(),
        id,
        model: [&v["model_name"], &v["scsi_model_name"]]
            .iter()
            .find_map(|m| m.as_str())
            .unwrap_or_default()
            .to_owned(),
        serial: v["serial_number"].as_str().unwrap_or_default().to_owned(),
        bytes: v["user_capacity"]["bytes"].as_u64().unwrap_or(0),
        celsius: v["temperature"]["current"].as_i64().filter(|t| (1..150).contains(t)),
        hours: v["power_on_time"]["hours"].as_u64(),
        ..Default::default()
    };
    let passed = v["smart_status"]["passed"].as_bool();
    let mut add = |status: Status, code: &str, n: u64| {
        if item.status != Status::Failing {
            item.status = status;
        }
        item.reasons.push(Reason { code: code.into(), n });
    };
    if passed == Some(false) {
        add(Status::Failing, "smart_failed", 0);
    }
    for a in v["ata_smart_attributes"]["table"].as_array().into_iter().flatten() {
        let code = match a["id"].as_u64() {
            Some(5) => "reallocated",
            Some(197) => "pending",
            Some(198) => "uncorrectable",
            _ => continue,
        };
        // Some vendors pack more into the raw number; the text starts with the count.
        let raw = a["raw"]["string"].as_str().unwrap_or_default();
        let digits: String = raw.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u64>()
            && n > 0
        {
            add(Status::Warning, code, n);
        }
    }
    let nvme = &v["nvme_smart_health_information_log"];
    let num = |k: &str| nvme[k].as_u64().unwrap_or(0);
    // Bit 1 is only "hotter than its limit"; temperature has its own alerts.
    if num("critical_warning") & !2 != 0 {
        add(Status::Failing, "nvme_critical", num("critical_warning"));
    }
    if nvme["available_spare"].is_u64() && num("available_spare") < num("available_spare_threshold") {
        add(Status::Failing, "spare", num("available_spare"));
    }
    if num("percentage_used") >= 90 {
        add(Status::Warning, "worn", num("percentage_used"));
    }
    if num("media_errors") > 0 {
        add(Status::Warning, "media_errors", num("media_errors"));
    }
    if item.reasons.is_empty() {
        if passed == Some(true) {
            item.status = Status::Ok;
        } else {
            // A USB adapter that passes nothing on, no permission, or no SMART at all.
            item.reasons.push(Reason {
                code: "unreadable".into(),
                n: 0,
            });
        }
    }
    item
}

/// Reads `/proc/mdstat`.
fn raids(text: &str) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    for line in text.lines() {
        if let Some((name, rest)) = line.split_once(" : ")
            && name.starts_with("md")
        {
            let mut words = rest.split_whitespace();
            let running = words.next() == Some("active");
            let level = words
                .find(|w| w.starts_with("raid") || *w == "linear")
                .unwrap_or_default();
            let mut item = Item {
                kind: "raid".into(),
                id: name.trim().into(),
                model: level.to_uppercase(),
                status: if running { Status::Ok } else { Status::Unknown },
                ..Default::default()
            };
            let failed = rest.matches("(F)").count() as u64;
            if failed > 0 {
                item.status = Status::Failing;
                item.reasons.push(Reason {
                    code: "raid_failed".into(),
                    n: failed,
                });
            }
            if !running {
                item.reasons.push(Reason {
                    code: "raid_inactive".into(),
                    n: 0,
                });
            }
            out.push(item);
            continue;
        }
        let Some(item) = out.last_mut() else { continue };
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.get(1) == Some(&"blocks")
            && let Some(kb) = words[0].parse::<u64>().ok()
        {
            item.bytes = kb * 1024;
            // "[2/1] [U_]": wanted and working members.
            let missing = words.iter().find_map(|w| {
                let (want, have) = w.strip_prefix('[')?.strip_suffix(']')?.split_once('/')?;
                want.parse::<u64>().ok()?.checked_sub(have.parse().ok()?)
            });
            if let Some(n) = missing.filter(|n| *n > 0) {
                item.status = Status::Failing;
                item.reasons.push(Reason {
                    code: "raid_degraded".into(),
                    n,
                });
            }
        } else if let Some(at) = words.iter().position(|w| *w == "recovery" || *w == "reshape") {
            let pct = words[at..]
                .iter()
                .find_map(|w| w.trim_start_matches('=').strip_suffix('%')?.parse::<f64>().ok());
            item.reasons.push(Reason {
                code: "raid_rebuilding".into(),
                n: pct.unwrap_or(0.0) as u64,
            });
        }
    }
    out
}

/// Reads `zpool list -H -o name,health`.
fn pools(text: &str) -> Vec<Item> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(name, health)| {
            let (status, code) = match health.trim() {
                "ONLINE" => (Status::Ok, None),
                "DEGRADED" => (Status::Failing, Some("pool_degraded")),
                "FAULTED" | "UNAVAIL" | "SUSPENDED" | "REMOVED" => (Status::Failing, Some("pool_faulted")),
                _ => (Status::Unknown, Some("unreadable")),
            };
            Item {
                kind: "pool".into(),
                id: name.into(),
                model: "ZFS".into(),
                status,
                reasons: code.map(|c| Reason { code: c.into(), n: 0 }).into_iter().collect(),
                ..Default::default()
            }
        })
        .collect()
}

impl Item {
    /// "WDC WD40EFRX (sda)", for alerts.
    pub fn label(&self) -> String {
        match (self.kind.as_str(), self.model.is_empty()) {
            ("drive", false) => format!("{} ({})", self.model, self.id),
            ("raid", _) => format!("RAID {}", self.id),
            ("pool", _) => tr!("pool {}", "Pool {}", self.id),
            _ => tr!("drive {}", "Laufwerk {}", self.id),
        }
    }

    pub fn why(&self) -> String {
        let list: Vec<String> = self.reasons.iter().map(Reason::text).collect();
        list.join(", ")
    }
}

impl Reason {
    fn text(&self) -> String {
        let n = self.n;
        match self.code.as_str() {
            "smart_failed" => tr!(
                "the drive says it is about to fail. Save your data and replace it",
                "das Laufwerk meldet, dass es bald ausfällt. Sichere deine Daten und tausche es aus"
            ),
            "reallocated" => tr!("{n} replaced sectors", "{n} ersetzte Sektoren"),
            "pending" => tr!("{n} unreadable sectors", "{n} nicht lesbare Sektoren"),
            "uncorrectable" => tr!("{n} sectors lost for good", "{n} endgültig verlorene Sektoren"),
            "spare" => tr!("only {n}% spare blocks left", "nur noch {n} % Reserveblöcke"),
            "worn" => tr!("{n}% of its write life used", "{n} % der Schreiblebensdauer verbraucht"),
            "media_errors" => tr!("{n} data errors", "{n} Datenfehler"),
            "raid_failed" => tr!("{n} failed drive(s)", "{n} ausgefallene(s) Laufwerk(e)"),
            "raid_degraded" => tr!("{n} drive(s) missing", "{n} Laufwerk(e) fehlen"),
            "raid_rebuilding" => tr!("rebuilding, {n}% done", "wird wiederhergestellt, {n} % fertig"),
            "raid_inactive" => tr!("not running", "läuft nicht"),
            "pool_degraded" => tr!(
                "a drive is missing or failed",
                "ein Laufwerk fehlt oder ist ausgefallen"
            ),
            "pool_faulted" => tr!("the pool cannot be used", "der Pool ist nicht nutzbar"),
            _ => tr!(
                "the drive reports a critical problem",
                "das Laufwerk meldet ein kritisches Problem"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn codes(i: &Item) -> Vec<(&str, u64)> {
        i.reasons.iter().map(|r| (r.code.as_str(), r.n)).collect()
    }

    #[test]
    fn ata_drive() {
        let mut v = json!({
            "smartctl": { "exit_status": 0 }, "model_name": "WDC WD40EFRX", "serial_number": "X1",
            "user_capacity": { "bytes": 4000787030016u64 }, "smart_status": { "passed": true },
            "temperature": { "current": 34 }, "power_on_time": { "hours": 41000 },
            "ata_smart_attributes": { "table": [
                { "id": 5, "raw": { "value": 0, "string": "0" } },
                { "id": 194, "raw": { "value": 9, "string": "34" } },
                { "id": 197, "raw": { "value": 0, "string": "0" } }
            ] }
        });
        let d = drive("/dev/sda", &v, &[]);
        assert_eq!((d.status, d.celsius, d.hours), (Status::Ok, Some(34), Some(41000)));
        v["ata_smart_attributes"]["table"][0]["raw"]["string"] = json!("24 (0 3)");
        v["ata_smart_attributes"]["table"][2]["raw"]["string"] = json!("8");
        let d = drive("/dev/sda", &v, &[]);
        assert_eq!(d.status, Status::Warning);
        assert_eq!(codes(&d), [("reallocated", 24), ("pending", 8)]);
        v["smart_status"]["passed"] = json!(false);
        let d = drive("/dev/sda", &v, &[]);
        assert_eq!(d.status, Status::Failing);
        assert!(d.why().starts_with("the drive says"));
        assert_eq!(d.label(), "WDC WD40EFRX (sda)");
    }

    #[test]
    fn nvme_drive() {
        let mut v = json!({ "model_name": "Samsung 980", "smart_status": { "passed": true },
            "nvme_smart_health_information_log": { "critical_warning": 2, "available_spare": 100,
                "available_spare_threshold": 10, "percentage_used": 3, "media_errors": 0 } });
        assert_eq!(drive("/dev/nvme0", &v, &[]).status, Status::Ok);
        v["nvme_smart_health_information_log"]["percentage_used"] = json!(97);
        assert_eq!(codes(&drive("/dev/nvme0", &v, &[])), [("worn", 97)]);
        v["nvme_smart_health_information_log"]["available_spare"] = json!(4);
        assert_eq!(drive("/dev/nvme0", &v, &[]).status, Status::Failing);
    }

    #[test]
    fn what_cannot_be_read_is_unknown() {
        let denied = json!({ "smartctl": { "messages": [{ "string": "Smartctl open device: /dev/sda failed: Permission denied" }] } });
        let d = drive("/dev/sda", &denied, &[]);
        assert_eq!((d.status, codes(&d)), (Status::Unknown, vec![("unreadable", 0)]));
        assert_eq!(drive("/dev/sda", &Value::Null, &[]).status, Status::Unknown);
    }

    #[test]
    fn a_sleeping_drive_keeps_its_last_reading() {
        let v = json!({ "smartctl": { "messages": [{ "string": "Device is in STANDBY mode, exit(2)" }] } });
        let old = Item {
            kind: "drive".into(),
            id: "sda".into(),
            status: Status::Warning,
            celsius: Some(30),
            ..Default::default()
        };
        let d = drive("/dev/sda", &v, &[old]);
        assert_eq!((d.status, d.asleep, d.celsius), (Status::Warning, true, None));
        assert_eq!(drive("/dev/sdb", &v, &[]).status, Status::Unknown);
    }

    #[test]
    fn only_plain_device_paths() {
        let v = json!({ "devices": [
            { "name": "/dev/sda", "type": "scsi" }, { "name": "/dev/bus/0", "type": "megaraid,1" },
            { "name": "/dev/sda;reboot", "type": "scsi" }, { "name": "--all", "type": "scsi" }
        ] });
        assert_eq!(
            devices(&v),
            [
                ("/dev/sda".into(), None),
                ("/dev/bus/0".into(), Some("megaraid,1".into()))
            ]
        );
    }

    #[test]
    fn mdstat() {
        let good = "Personalities : [raid1] [raid6]\nmd0 : active raid1 sdb1[1] sda1[0]\n      976630464 blocks super 1.2 [2/2] [UU]\n      bitmap: 0/8 pages [0KB], 65536KB chunk\n\nunused devices: <none>\n";
        let r = raids(good);
        assert_eq!(r.len(), 1);
        assert_eq!(
            (r[0].id.as_str(), r[0].model.as_str(), r[0].status),
            ("md0", "RAID1", Status::Ok)
        );
        assert_eq!(r[0].bytes, 976630464 * 1024);
        let bad = "md1 : active (auto-read-only) raid5 sdd1[4] sdc1[2](F) sdb1[1] sda1[0]\n      2929890816 blocks super 1.2 level 5, 512k chunk, algorithm 2 [4/3] [UU_U]\n      [==>..................]  recovery = 12.6% (123/976) finish=100.0min speed=1K/sec\n";
        let r = raids(bad);
        assert_eq!(r[0].status, Status::Failing);
        assert_eq!(
            codes(&r[0]),
            [("raid_failed", 1), ("raid_degraded", 1), ("raid_rebuilding", 12)]
        );
        // The monthly check of a whole array is not a problem.
        let check = "md0 : active raid1 sdb1[1] sda1[0]\n      9 blocks super 1.2 [2/2] [UU]\n      [=>...]  check = 5.0% (1/9) finish=1min speed=1K/sec\n";
        assert_eq!(raids(check)[0].status, Status::Ok);
    }

    #[test]
    fn zfs() {
        let p = pools("tank\tONLINE\nbackup\tDEGRADED\nodd\tNEW\n");
        let s: Vec<_> = p.iter().map(|i| i.status).collect();
        assert_eq!(s, [Status::Ok, Status::Failing, Status::Unknown]);
    }
}
