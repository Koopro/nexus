//! Host metrics, sampled in the background so requests never block on sysinfo.

use std::{collections::VecDeque, sync::Arc, time::Duration};

use serde::Serialize;
use sysinfo::{Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, RefreshKind, System};
use tokio::sync::RwLock;

pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
/// 10 minutes of history at one sample every 2 s.
const HISTORY_LEN: usize = 300;

#[derive(Debug, Clone, Serialize, Default)]
pub struct Snapshot {
    pub timestamp: u64,
    pub hostname: String,
    pub os: String,
    pub kernel: String,
    pub arch: String,
    pub uptime_secs: u64,
    pub load: [f64; 3],
    pub cpu: Cpu,
    pub memory: Memory,
    pub disks: Vec<Disk>,
    pub networks: Vec<Network>,
    pub temperatures: Vec<Temperature>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Cpu {
    pub brand: String,
    pub cores: usize,
    pub usage: f32,
    pub per_core: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Memory {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Disk {
    pub name: String,
    pub mount: String,
    pub fs: String,
    pub total: u64,
    pub available: u64,
    pub removable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Network {
    pub interface: String,
    /// Bytes per second over the last sample.
    pub rx_rate: u64,
    pub tx_rate: u64,
    pub rx_total: u64,
    pub tx_total: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Temperature {
    pub label: String,
    pub celsius: f32,
}

/// One point in the rolling history used for charts.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Point {
    pub t: u64,
    pub cpu: f32,
    pub mem: f32,
    pub rx: u64,
    pub tx: u64,
}

#[derive(Default)]
pub struct Metrics {
    pub latest: Snapshot,
    /// `latest` as JSON, serialized once per sample so requests only copy a buffer.
    pub latest_json: bytes::Bytes,
    pub history: VecDeque<Point>,
}

impl Metrics {
    /// History points newer than `since` (unix seconds), serialized as a JSON array.
    pub fn history_json(&self, since: u64) -> Vec<u8> {
        let start = self.history.partition_point(|p| p.t <= since);
        let points: Vec<&Point> = self.history.range(start..).collect();
        serde_json::to_vec(&points).unwrap_or_else(|_| b"[]".to_vec())
    }
}

pub type SharedMetrics = Arc<RwLock<Metrics>>;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Interfaces that only add noise to the dashboard.
fn is_virtual_iface(name: &str) -> bool {
    name == "lo" || name.starts_with("veth") || name.starts_with("br-") || name.starts_with("docker")
}

/// Pseudo and container filesystems that would duplicate the real disks.
fn is_noise_mount(mount: &str, fs: &str) -> bool {
    matches!(fs, "overlay" | "tmpfs" | "squashfs" | "devtmpfs")
        || mount.starts_with("/var/lib/docker")
        || mount.starts_with("/snap")
        || mount.starts_with("/boot/efi")
}

pub fn spawn_sampler(data_dir: std::path::PathBuf) -> SharedMetrics {
    let shared: SharedMetrics = Arc::default();
    let out = shared.clone();
    std::thread::Builder::new()
        .name("nexus-sampler".into())
        .spawn(move || sample_loop(out, data_dir))
        .expect("spawning sampler thread");
    shared
}

fn sample_loop(shared: SharedMetrics, data_dir: std::path::PathBuf) {
    let mut recorder = crate::history::Recorder::new(data_dir);
    let refresh = RefreshKind::nothing()
        .with_cpu(CpuRefreshKind::everything())
        .with_memory(MemoryRefreshKind::everything());
    let mut sys = match System::new_with_specifics(refresh) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("system metrics unavailable: {e}");
            return;
        }
    };
    let mut disks = Disks::new_with_refreshed_list().ok();
    let mut nets = Networks::new_with_refreshed_list().ok();
    let mut comps = Components::new_with_refreshed_list().ok();
    let mut tick: u64 = 0;
    // These never change while the process runs; reading them every sample costs file reads.
    let hostname = System::host_name().unwrap_or_default();
    let os = System::long_os_version().unwrap_or_default();
    let kernel = System::kernel_version().unwrap_or_default();
    let arch = System::cpu_arch();

    loop {
        std::thread::sleep(SAMPLE_INTERVAL);
        tick += 1;
        sys.refresh_specifics(refresh);
        // Mounts change rarely; re-list every minute, refresh usage every sample.
        if let Some(d) = disks.as_mut() {
            d.refresh(tick.is_multiple_of(30));
        }
        if let Some(n) = nets.as_mut() {
            n.refresh(true);
        }
        if let Some(c) = comps.as_mut() {
            c.refresh(tick.is_multiple_of(30));
        }

        let secs = SAMPLE_INTERVAL.as_secs().max(1);
        let cpus = sys.cpus();
        let load = System::load_average().unwrap_or(sysinfo::LoadAvg {
            one: 0.0,
            five: 0.0,
            fifteen: 0.0,
        });

        let networks: Vec<Network> = nets
            .iter()
            .flat_map(|n| n.iter())
            .filter(|(name, _)| !is_virtual_iface(&name.to_string_lossy()))
            .map(|(name, d)| Network {
                interface: name.to_string_lossy().into_owned(),
                rx_rate: d.received() / secs,
                tx_rate: d.transmitted() / secs,
                rx_total: d.total_received(),
                tx_total: d.total_transmitted(),
            })
            .collect();

        let mut seen = std::collections::HashSet::new();
        let disks_out: Vec<Disk> = disks
            .iter()
            .flat_map(|d| d.iter())
            .filter_map(|d| {
                let mount = d.mount_point().to_string_lossy().into_owned();
                let fs = d.file_system().to_string_lossy().into_owned();
                let name = d.name().to_string_lossy().into_owned();
                if is_noise_mount(&mount, &fs) || d.total_space() == 0 || !seen.insert(name.clone()) {
                    return None;
                }
                Some(Disk {
                    name,
                    mount,
                    fs,
                    total: d.total_space(),
                    available: d.available_space(),
                    removable: d.is_removable(),
                })
            })
            .collect();

        let temperatures: Vec<Temperature> = comps
            .iter()
            .flat_map(|c| c.iter())
            .filter_map(|c| {
                c.temperature()
                    .filter(|t| t.is_finite() && *t > 0.0)
                    .map(|t| Temperature {
                        label: c.label().to_string(),
                        celsius: t,
                    })
            })
            .collect();

        let snap = Snapshot {
            timestamp: now(),
            hostname: hostname.clone(),
            os: os.clone(),
            kernel: kernel.clone(),
            arch: arch.clone(),
            uptime_secs: System::uptime().unwrap_or(0),
            load: [load.one, load.five, load.fifteen],
            cpu: Cpu {
                brand: cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
                cores: cpus.len(),
                usage: sys.global_cpu_usage(),
                per_core: cpus.iter().map(|c| c.usage()).collect(),
            },
            memory: Memory {
                total: sys.total_memory(),
                used: sys.used_memory(),
                available: sys.available_memory(),
                swap_total: sys.total_swap(),
                swap_used: sys.used_swap(),
            },
            disks: disks_out,
            networks,
            temperatures,
        };

        let point = Point {
            t: snap.timestamp,
            cpu: snap.cpu.usage,
            mem: if snap.memory.total > 0 {
                snap.memory.used as f32 / snap.memory.total as f32 * 100.0
            } else {
                0.0
            },
            rx: snap.networks.iter().map(|n| n.rx_rate).sum(),
            tx: snap.networks.iter().map(|n| n.tx_rate).sum(),
        };

        recorder.observe(&point, &snap.disks);
        let json = bytes::Bytes::from(serde_json::to_vec(&snap).unwrap_or_default());
        let mut m = shared.blocking_write();
        m.latest = snap;
        m.latest_json = json;
        m.history.push_back(point);
        while m.history.len() > HISTORY_LEN {
            m.history.pop_front();
        }
    }
}
