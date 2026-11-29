//! Resumen de salud para la pestaña Inicio: temperatura de la CPU, servicios
//! fallidos, reinicio pendiente, presión de memoria y las apps que más RAM usan
//! (medido con PSS: memoria real, repartiendo la compartida entre procesos).

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryHog {
    pub name: String,
    pub pss_bytes: u64,
    pub pids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthSummary {
    pub cpu_temp_c: Option<f32>,
    pub failed_units: Vec<String>,
    pub reboot_required: bool,
    /// % del tiempo en que algún proceso esperó por memoria (PSI, últimos 60 s).
    pub memory_pressure: Option<f32>,
    pub top_memory: Vec<MemoryHog>,
}

/// Temperatura del paquete de la CPU (coretemp en Intel, k10temp en AMD).
fn cpu_temp() -> Option<f32> {
    for e in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let dir = e.path();
        let name = fs::read_to_string(dir.join("name")).unwrap_or_default();
        if !matches!(
            name.trim(),
            "coretemp" | "k10temp" | "zenpower" | "cpu_thermal"
        ) {
            continue;
        }
        let max = (1..=64)
            .filter_map(|i| fs::read_to_string(dir.join(format!("temp{i}_input"))).ok())
            .filter_map(|v| v.trim().parse::<f32>().ok())
            .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))));
        if let Some(milli) = max {
            return Some(milli / 1000.0);
        }
    }
    None
}

fn failed(user: bool) -> Vec<String> {
    let mut args = vec!["--failed", "--no-legend", "--plain"];
    if user {
        args.insert(0, "--user");
    }
    Command::new("/usr/bin/systemctl")
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn memory_pressure() -> Option<f32> {
    let raw = fs::read_to_string("/proc/pressure/memory").ok()?;
    raw.lines()
        .find(|l| l.starts_with("some"))?
        .split_whitespace()
        .find_map(|kv| kv.strip_prefix("avg60="))?
        .parse()
        .ok()
}

/// Nombre legible: la app de GNOME/Flatpak si el proceso está en su grupo, si no el comando.
fn group_name(dir: &Path, comm: &str) -> String {
    fs::read_to_string(dir.join("cgroup"))
        .ok()
        .and_then(|c| {
            c.lines()
                .filter_map(|l| l.rsplit('/').next())
                .find_map(crate::app::apps_catalog::app_id_from_unit)
        })
        // org.keepassxc.KeePassXC → KeePassXC
        .map(|id| id.rsplit('.').next().unwrap_or(&id).to_owned())
        .unwrap_or_else(|| comm.to_owned())
}

fn top_memory(limit: usize) -> Vec<MemoryHog> {
    let uid = unsafe { libc::getuid() };
    let me = std::process::id();
    let mut groups: HashMap<String, MemoryHog> = HashMap::new();
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == me || e.metadata().map(|m| m.uid()).ok() != Some(uid) {
            continue;
        }
        let dir = e.path();
        let pss_kb: u64 = fs::read_to_string(dir.join("smaps_rollup"))
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Pss:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse().ok())
            })
            .unwrap_or(0);
        if pss_kb == 0 {
            continue;
        }
        let comm = fs::read_to_string(dir.join("comm"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let name = group_name(&dir, &comm);
        let g = groups.entry(name.clone()).or_insert_with(|| MemoryHog {
            name,
            pss_bytes: 0,
            pids: Vec::new(),
        });
        g.pss_bytes += pss_kb * 1024;
        g.pids.push(pid);
    }
    let mut v: Vec<MemoryHog> = groups.into_values().collect();
    v.sort_by_key(|g| std::cmp::Reverse(g.pss_bytes));
    v.truncate(limit);
    v
}

pub fn summary() -> HealthSummary {
    let mut failed_units = failed(false);
    failed_units.extend(failed(true).into_iter().map(|u| format!("{u} (usuario)")));
    HealthSummary {
        cpu_temp_c: cpu_temp(),
        failed_units,
        reboot_required: Path::new("/run/reboot-required").exists(),
        memory_pressure: memory_pressure(),
        top_memory: top_memory(6),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "lee el equipo real: cargo test -- --ignored --nocapture"]
    fn reads_this_machine() {
        let s = super::summary();
        println!(
            "CPU {:?} °C · fallidos {:?} · reinicio {} · presión {:?}",
            s.cpu_temp_c, s.failed_units, s.reboot_required, s.memory_pressure
        );
        for h in s.top_memory {
            println!(
                "  {:<24} {:>6} MB  ({} procesos)",
                h.name,
                h.pss_bytes / 1_048_576,
                h.pids.len()
            );
        }
    }
}
