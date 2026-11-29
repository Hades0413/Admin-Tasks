//! Discos físicos: inventario (modelo, tipo, tamaño, montajes) y E/S por disco.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::domain::performance::DiskIoSample;
use crate::infra::procfs::{self, DiskCounters};

#[derive(Debug, Clone)]
struct DiskMeta {
    model: String,
    kind: String,
    size_bytes: u64,
}

/// Calcula velocidades por disco entre dos lecturas de `/proc/diskstats`.
pub struct DiskIoTracker {
    meta: HashMap<String, DiskMeta>,
    last: HashMap<String, DiskCounters>,
    samples_since_rescan: u32,
}

/// Cada cuántas muestras se vuelve a leer el inventario (detecta USB conectados).
const RESCAN_EVERY: u32 = 10;

impl DiskIoTracker {
    pub fn new() -> Self {
        let last = procfs::read_disk_counters()
            .into_iter()
            .map(|c| (c.name.clone(), c))
            .collect();
        Self {
            meta: HashMap::new(),
            last,
            samples_since_rescan: RESCAN_EVERY,
        }
    }

    pub fn sample(&mut self, elapsed_secs: f64) -> Vec<DiskIoSample> {
        let counters = procfs::read_disk_counters();
        if self.samples_since_rescan >= RESCAN_EVERY
            || counters.iter().any(|c| !self.meta.contains_key(&c.name))
        {
            self.meta = counters
                .iter()
                .map(|c| (c.name.clone(), read_meta(&c.name)))
                .collect();
            self.samples_since_rescan = 0;
        }
        self.samples_since_rescan += 1;

        let mounts = mounts_by_disk();
        let elapsed_ms = (elapsed_secs * 1000.0).max(1.0);
        let rate = |delta: u64| (delta as f64 / elapsed_secs.max(f64::EPSILON)) as u64;

        let samples = counters
            .iter()
            .filter(|c| self.meta.get(&c.name).is_some_and(|m| m.size_bytes > 0))
            .map(|c| {
                let prev = self.last.get(&c.name);
                let delta = |f: fn(&DiskCounters) -> u64| {
                    prev.map(|p| f(c).saturating_sub(f(p))).unwrap_or(0)
                };
                let meta = self
                    .meta
                    .get(&c.name)
                    .cloned()
                    .unwrap_or_else(|| read_meta(&c.name));
                DiskIoSample {
                    name: c.name.clone(),
                    model: meta.model,
                    kind: meta.kind,
                    size_bytes: meta.size_bytes,
                    read_bps: rate(delta(|x| x.read_bytes)),
                    write_bps: rate(delta(|x| x.write_bytes)),
                    active_pct: ((delta(|x| x.io_ms) as f64 / elapsed_ms) * 100.0).clamp(0.0, 100.0)
                        as f32,
                    mounts: mounts.get(&c.name).cloned().unwrap_or_default(),
                }
            })
            .collect();

        self.last = counters.into_iter().map(|c| (c.name.clone(), c)).collect();
        samples
    }
}

impl Default for DiskIoTracker {
    fn default() -> Self {
        Self::new()
    }
}

fn read_meta(name: &str) -> DiskMeta {
    let base = Path::new("/sys/block").join(name);
    let read = |rel: &str| {
        fs::read_to_string(base.join(rel))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    let sectors: u64 = read("size").parse().unwrap_or(0);
    let rotational = read("queue/rotational") == "1";
    let usb = fs::canonicalize(&base)
        .map(|p| p.to_string_lossy().contains("/usb"))
        .unwrap_or(false);
    let kind = if usb {
        "USB"
    } else if name.starts_with("nvme") {
        "SSD NVMe"
    } else if rotational {
        "HDD"
    } else {
        "SSD"
    };
    let model = [read("device/model"), read("device/name")]
        .into_iter()
        .find(|m| !m.is_empty())
        .unwrap_or_default();
    DiskMeta {
        model,
        kind: kind.into(),
        size_bytes: sectors * 512,
    }
}

/// Disco físico → puntos de montaje de sus particiones (resuelve LVM/LUKS vía `slaves`).
fn mounts_by_disk() -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(content) = fs::read_to_string("/proc/self/mounts") else {
        return out;
    };
    for line in content.lines() {
        let mut f = line.split_whitespace();
        let (Some(dev), Some(mount)) = (f.next(), f.next()) else {
            continue;
        };
        let Some(dev) = dev.strip_prefix("/dev/") else {
            continue;
        };
        if mount.starts_with("/snap/") || mount.starts_with("/var/snap/") {
            continue;
        }
        let mount = mount.replace("\\040", " ");
        for disk in physical_parents(dev) {
            let entry = out.entry(disk).or_default();
            if !entry.contains(&mount) {
                entry.push(mount.clone());
            }
        }
    }
    out
}

/// Disco(s) físico(s) que sostienen un dispositivo de bloque.
pub fn physical_parents(dev: &str) -> Vec<String> {
    let dev = fs::canonicalize(Path::new("/dev").join(dev))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| dev.to_owned());
    let class = Path::new("/sys/class/block").join(&dev);
    // Partición: el directorio padre en sysfs es el disco.
    if class.join("partition").exists() {
        return fs::canonicalize(&class)
            .ok()
            .and_then(|p| {
                p.parent()
                    .and_then(|pp| pp.file_name())
                    .map(|n| vec![n.to_string_lossy().into_owned()])
            })
            .unwrap_or_default();
    }
    // device-mapper (LVM/LUKS): recorrer sus `slaves`.
    if let Ok(slaves) = fs::read_dir(class.join("slaves")) {
        let parents: Vec<String> = slaves
            .flatten()
            .flat_map(|s| physical_parents(&s.file_name().to_string_lossy()))
            .collect();
        if !parents.is_empty() {
            return parents;
        }
    }
    if Path::new("/sys/block").join(&dev).exists() {
        vec![dev]
    } else {
        Vec::new()
    }
}
