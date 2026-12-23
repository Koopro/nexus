//! What a machine remembers for longer than the live charts: 30 days of CPU, memory and network
//! in 5-minute steps, and how full each disk was.
//!
//! `metrics.bin` is a ring of fixed 32-byte records, so it never grows past 270 KB and one
//! record is written every 5 minutes. It is read only when a chart asks; nothing is kept in
//! memory. `disk-usage.json` gets one value per disk every 6 hours.

use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    system::{Disk, Point},
};

const STEP: u64 = 300;
const SLOTS: u64 = 30 * 86_400 / STEP;
const RECORD: usize = 32;

const DISK_STEP: u64 = 6 * 3600;
const DISK_POINTS: usize = 120;
const MAX_DISKS: usize = 32;

/// One slot. Rates are bytes per second.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Slot {
    pub t: u64,
    pub cpu: f32,
    pub mem: f32,
    pub rx: f32,
    pub tx: f32,
    pub cpu_max: f32,
    pub mem_max: f32,
    pub rx_max: f32,
    pub tx_max: f32,
}

impl Slot {
    /// time u32, then cpu, cpu_max, mem, mem_max in 1/100 % as u16, then the rates as f32.
    /// The last 4 bytes are free.
    fn encode(&self) -> [u8; RECORD] {
        let mut b = [0u8; RECORD];
        b[..4].copy_from_slice(&(self.t as u32).to_le_bytes());
        for (i, v) in [self.cpu, self.cpu_max, self.mem, self.mem_max].iter().enumerate() {
            b[4 + i * 2..6 + i * 2].copy_from_slice(&((v * 100.0) as u16).to_le_bytes());
        }
        for (i, v) in [self.rx, self.rx_max, self.tx, self.tx_max].iter().enumerate() {
            b[12 + i * 4..16 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    fn decode(b: &[u8]) -> Self {
        let pct = |i: usize| f32::from(u16::from_le_bytes([b[i], b[i + 1]])) / 100.0;
        let rate = |i: usize| {
            let v = f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
            if v.is_finite() { v } else { 0.0 }
        };
        Self {
            t: u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            cpu: pct(4),
            cpu_max: pct(6),
            mem: pct(8),
            mem_max: pct(10),
            rx: rate(12),
            rx_max: rate(16),
            tx: rate(20),
            tx_max: rate(24),
        }
    }

    /// Adds `o` to a sum; [`Slot::mean`] turns it into an average.
    fn add(&mut self, o: &Slot) {
        self.cpu += o.cpu;
        self.mem += o.mem;
        self.rx += o.rx;
        self.tx += o.tx;
        self.cpu_max = self.cpu_max.max(o.cpu_max);
        self.mem_max = self.mem_max.max(o.mem_max);
        self.rx_max = self.rx_max.max(o.rx_max);
        self.tx_max = self.tx_max.max(o.tx_max);
    }

    fn mean(mut self, n: f32) -> Self {
        for v in [&mut self.cpu, &mut self.mem, &mut self.rx, &mut self.tx] {
            *v /= n;
        }
        self
    }
}

fn metrics_path(dir: &Path) -> PathBuf {
    dir.join("metrics.bin")
}
fn disks_path(dir: &Path) -> PathBuf {
    dir.join("disk-usage.json")
}

/// Fed by the sampler thread every 2 seconds.
pub struct Recorder {
    dir: PathBuf,
    sum: Slot,
    n: f32,
    disks_at: u64,
}

impl Recorder {
    pub fn new(dir: PathBuf) -> Self {
        let disks_at = read_disks(&dir)
            .values()
            .filter_map(|d| d.points.last())
            .map(|p| p.0)
            .max()
            .unwrap_or(0);
        Self {
            dir,
            sum: Slot::default(),
            n: 0.0,
            disks_at,
        }
    }

    pub fn observe(&mut self, p: &Point, disks: &[Disk]) {
        let t = p.t - p.t % STEP;
        if self.n > 0.0 && self.sum.t != t {
            if let Err(e) = write_slot(&self.dir, &self.sum.mean(self.n)) {
                tracing::debug!("metrics history: {e}");
            }
            self.n = 0.0;
        }
        if self.n == 0.0 {
            self.sum = Slot {
                t,
                ..Default::default()
            };
        }
        let (rx, tx) = (p.rx as f32, p.tx as f32);
        self.sum.add(&Slot {
            t,
            cpu: p.cpu,
            mem: p.mem,
            rx,
            tx,
            cpu_max: p.cpu,
            mem_max: p.mem,
            rx_max: rx,
            tx_max: tx,
        });
        self.n += 1.0;

        // `abs_diff`: a clock that was ahead must not stop recording until it is caught up.
        if p.t.abs_diff(self.disks_at) >= DISK_STEP && !disks.is_empty() {
            self.disks_at = p.t;
            if let Err(e) = record_disks(&self.dir, p.t, disks) {
                tracing::debug!("disk usage history: {e}");
            }
        }
    }
}

fn write_slot(dir: &Path, s: &Slot) -> std::io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(metrics_path(dir))?;
    f.seek(SeekFrom::Start(s.t / STEP % SLOTS * RECORD as u64))?;
    f.write_all(&s.encode())
}

/// The last `span` seconds, averaged into steps of `step`. Times without data are left out.
fn read_slots(dir: &Path, now: u64, span: u64, step: u64) -> Vec<Slot> {
    let mut bytes = Vec::new();
    let read = File::open(metrics_path(dir)).and_then(|f| f.take(SLOTS * RECORD as u64).read_to_end(&mut bytes));
    if read.is_err() {
        return vec![];
    }
    let from = (now - now % step).saturating_sub(span);
    let mut buckets: BTreeMap<u64, (Slot, f32)> = BTreeMap::new();
    for s in bytes.as_chunks::<RECORD>().0.iter().map(|r| Slot::decode(r)) {
        if s.t == 0 || s.t < from || s.t > now {
            continue;
        }
        let (sum, n) = buckets.entry(s.t - s.t % step).or_default();
        sum.add(&s);
        *n += 1.0;
    }
    buckets
        .into_iter()
        .map(|(t, (sum, n))| Slot { t, ..sum.mean(n) })
        .collect()
}

#[derive(Serialize)]
pub struct Range {
    /// Seconds between two points; a longer distance is a gap.
    step: u64,
    points: Vec<Slot>,
}

pub async fn range(state: &AppState, name: &str) -> Option<Range> {
    let (span, step) = match name {
        "day" => (86_400, STEP),
        "week" => (7 * 86_400, 6 * STEP),
        "month" => (30 * 86_400, 24 * STEP),
        _ => return None,
    };
    let dir = state.cfg.data_dir.clone();
    let now = crate::monitor::now() as u64;
    let points = tokio::task::spawn_blocking(move || read_slots(&dir, now, span, step))
        .await
        .unwrap_or_default();
    Some(Range { step, points })
}

#[derive(Default, Serialize, Deserialize)]
struct Usage {
    total: u64,
    /// (time, bytes used), oldest first.
    points: Vec<(u64, u64)>,
}

fn read_disks(dir: &Path) -> BTreeMap<String, Usage> {
    std::fs::read(disks_path(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn record_disks(dir: &Path, t: u64, disks: &[Disk]) -> anyhow::Result<()> {
    let mut all = read_disks(dir);
    let oldest = t.saturating_sub(DISK_STEP * DISK_POINTS as u64);
    for d in disks.iter().filter(|d| !d.removable) {
        if !all.contains_key(&d.mount) && all.len() >= MAX_DISKS {
            continue;
        }
        let u = all.entry(d.mount.clone()).or_default();
        if u.total != d.total {
            // Another or a resized disk: what was before says nothing about it.
            *u = Usage {
                total: d.total,
                points: vec![],
            };
        }
        u.points.push((t, d.total.saturating_sub(d.available)));
    }
    all.retain(|_, u| {
        u.points.retain(|p| (oldest..=t).contains(&p.0));
        !u.points.is_empty()
    });
    crate::setup::write_private(&disks_path(dir), &serde_json::to_vec(&all)?)
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Trend {
    mount: String,
    /// Days between the first and the last value.
    days: u64,
    /// Bytes more (or less) used over that time.
    delta: i64,
    /// Days until the disk is full if it goes on like this.
    full_in: Option<u64>,
}

/// Less history than this is no basis for a forecast.
const FORECAST_DAYS: u64 = 5;

fn trend(mount: String, u: &Usage) -> Option<Trend> {
    let (first, last) = (u.points.first()?, u.points.last()?);
    let days = (last.0 - first.0) / 86_400;
    if days == 0 {
        return None;
    }
    // Least squares, so one big file copied yesterday doesn't decide alone.
    let n = u.points.len() as f64;
    let x = |p: &(u64, u64)| (p.0 - first.0) as f64 / 86_400.0;
    let mx = u.points.iter().map(x).sum::<f64>() / n;
    let my = u.points.iter().map(|p| p.1 as f64).sum::<f64>() / n;
    let slope = u.points.iter().map(|p| (x(p) - mx) * (p.1 as f64 - my)).sum::<f64>()
        / u.points.iter().map(|p| (x(p) - mx).powi(2)).sum::<f64>();
    let left = u.total.saturating_sub(last.1) as f64 / slope;
    let sure = days >= FORECAST_DAYS && slope * days as f64 >= u.total as f64 / 200.0;
    Some(Trend {
        mount,
        days,
        delta: last.1 as i64 - first.1 as i64,
        full_in: (sure && left.is_finite() && left <= 365.0).then_some(left as u64),
    })
}

/// `GET /api/v1/storage/trend`
pub async fn trends(State(state): State<AppState>) -> Json<Vec<Trend>> {
    let dir = state.cfg.data_dir.clone();
    let all = tokio::task::spawn_blocking(move || read_disks(&dir))
        .await
        .unwrap_or_default();
    Json(all.into_iter().filter_map(|(m, u)| trend(m, &u)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("nexus-hist-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn point(t: u64, cpu: f32) -> Point {
        Point {
            t,
            cpu,
            mem: 50.0,
            rx: 1000,
            tx: 10,
        }
    }

    #[test]
    fn averages_and_peaks_survive_and_gaps_stay_gaps() {
        let dir = tmp();
        let start = 1_800_000_000 / 7200 * 7200;
        let mut r = Recorder::new(dir.clone());
        // Two slots, then half an hour off, then one more.
        for (t, cpu) in [(0, 10.0), (100, 90.0), (300, 20.0), (2100, 40.0), (2400, 1.0)] {
            r.observe(&point(start + t, cpu), &[]);
        }
        let day = read_slots(&dir, start + 2400, 86_400, STEP);
        assert_eq!(day.iter().map(|s| s.t - start).collect::<Vec<_>>(), [0, 300, 2100]);
        assert_eq!(
            (day[0].cpu, day[0].cpu_max, day[0].mem, day[0].rx),
            (50.0, 90.0, 50.0, 1000.0)
        );
        let month = read_slots(&dir, start + 2400, 30 * 86_400, 7200);
        assert_eq!(month.len(), 1);
        assert_eq!(month[0].cpu_max, 90.0);
        assert!((month[0].cpu - 36.67).abs() < 0.1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_ring_replaces_what_is_a_month_old() {
        let dir = tmp();
        let t = 1_800_000_000;
        let slot = |t, cpu| Slot {
            t,
            cpu,
            ..Default::default()
        };
        write_slot(&dir, &slot(t, 1.0)).unwrap();
        write_slot(&dir, &slot(t + SLOTS * STEP, 2.0)).unwrap();
        let now = t + SLOTS * STEP + 10;
        let all = read_slots(&dir, now, 30 * 86_400, STEP);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].cpu, 2.0);
        assert!(std::fs::metadata(metrics_path(&dir)).unwrap().len() <= SLOTS * RECORD as u64);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn disk_usage_and_forecast() {
        const GB: u64 = 1 << 30;
        let dir = tmp();
        let disk = |used: u64, total: u64| Disk {
            name: "sda1".into(),
            mount: "/data".into(),
            fs: "ext4".into(),
            total,
            available: total - used,
            removable: false,
        };
        let t = 1_800_000_000;
        for i in 0..40 {
            record_disks(&dir, t + i * DISK_STEP, &[disk(50 * GB + i * GB / 4, 100 * GB)]).unwrap();
        }
        let all = read_disks(&dir);
        let tr = trend("/data".into(), &all["/data"]).unwrap();
        // 1 GB a day, about 40 GB left.
        assert_eq!((tr.days, tr.full_in), (9, Some(40)));
        // A bigger disk starts over.
        record_disks(&dir, t + 41 * DISK_STEP, &[disk(60 * GB, 200 * GB)]).unwrap();
        assert_eq!(read_disks(&dir)["/data"].points.len(), 1);
        // One jump on the first day is no trend.
        let u = Usage {
            total: 100 * GB,
            points: vec![(t, GB), (t + 86_400, 40 * GB)],
        };
        assert_eq!(trend("/".into(), &u).unwrap().full_in, None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
