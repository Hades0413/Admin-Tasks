//! Monitorización de rendimiento y procesos sobre `sysinfo`.

use std::collections::HashMap;
use std::sync::Once;
use std::time::Instant;

use sysinfo::{
    CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessRefreshKind, ProcessesToUpdate,
    RefreshKind, System, UpdateKind, Users,
};

use crate::domain::performance::{DiskInfo, PerformanceSample, SystemInfo};
use crate::domain::process::{KillMode, ProcessInfo};
use crate::error::{AppError, AppResult};
use crate::infra::disks::DiskIoTracker;
use crate::infra::gpu::GpuMonitor;
use crate::infra::procfs;

/// Interfaces virtuales que duplicarían el tráfico real (Docker, bridges, VPN locales).
fn is_virtual_iface(name: &str) -> bool {
    name == "lo"
        || ["veth", "docker", "br-", "virbr", "vboxnet"]
            .iter()
            .any(|p| name.starts_with(p))
}

fn per_second(delta: u64, elapsed_secs: f64) -> u64 {
    if elapsed_secs <= f64::EPSILON {
        0
    } else {
        (delta as f64 / elapsed_secs) as u64
    }
}

/// Muestreador de métricas globales. No es `Sync`: vive en un hilo dedicado.
pub struct PerformanceMonitor {
    system: System,
    networks: Networks,
    disks: DiskIoTracker,
    gpus: GpuMonitor,
    last_instant: Instant,
}

impl PerformanceMonitor {
    pub fn new() -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_cpu_usage().with_frequency())
                .with_memory(MemoryRefreshKind::everything()),
        );
        Self {
            system,
            networks: Networks::new_with_refreshed_list(),
            disks: DiskIoTracker::new(),
            gpus: GpuMonitor::new(),
            last_instant: Instant::now(),
        }
    }

    /// `detail`: datos caros (frecuencia de CPU, detalle de GPU) solo cuando
    /// hay gráficas en tiempo real a la vista.
    pub fn sample(&mut self, detail: bool) -> PerformanceSample {
        let elapsed = self.last_instant.elapsed().as_secs_f64();
        self.last_instant = Instant::now();

        let cpu = CpuRefreshKind::nothing().with_cpu_usage();
        self.system
            .refresh_cpu_specifics(if detail { cpu.with_frequency() } else { cpu });
        self.system.refresh_memory();
        self.networks.refresh(true);

        let (rx, tx) = self
            .networks
            .iter()
            .filter(|(name, _)| !is_virtual_iface(name))
            .fold((0u64, 0u64), |(r, t), (_, data)| {
                (r + data.received(), t + data.transmitted())
            });

        let disks = self.disks.sample(elapsed);
        let gpus = self.gpus.sample(detail);

        let cpus = self.system.cpus();
        let load = System::load_average();

        PerformanceSample {
            timestamp_ms: crate::util::now_ms(),
            cpu_total: self.system.global_cpu_usage(),
            cpu_per_core: cpus.iter().map(|c| c.cpu_usage()).collect(),
            cpu_freq_mhz: cpus.iter().map(|c| c.frequency()).max().unwrap_or_default(),
            mem_used: self.system.used_memory(),
            mem_total: self.system.total_memory(),
            mem_available: self.system.available_memory(),
            swap_used: self.system.used_swap(),
            swap_total: self.system.total_swap(),
            net_rx_bps: per_second(rx, elapsed),
            net_tx_bps: per_second(tx, elapsed),
            disk_read_bps: disks.iter().map(|d| d.read_bps).sum(),
            disk_write_bps: disks.iter().map(|d| d.write_bps).sum(),
            disks,
            gpus,
            load_avg: [load.one, load.five, load.fifteen],
            uptime_secs: System::uptime(),
        }
    }
}

impl Default for PerformanceMonitor {
    fn default() -> Self {
        Self::new()
    }
}

pub fn system_info() -> SystemInfo {
    let system =
        System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()));
    let cpus = system.cpus();
    SystemInfo {
        hostname: System::host_name().unwrap_or_default(),
        os: System::long_os_version().unwrap_or_else(|| "Linux".into()),
        kernel: System::kernel_version().unwrap_or_default(),
        arch: System::cpu_arch(),
        cpu_brand: cpus
            .first()
            .map(|c| c.brand().trim().to_owned())
            .unwrap_or_default(),
        physical_cores: System::physical_core_count(),
        logical_cores: cpus.len(),
        boot_time: System::boot_time(),
    }
}

pub fn disks() -> Vec<DiskInfo> {
    let disks = Disks::new_with_refreshed_list();
    let mut list: Vec<DiskInfo> = disks
        .iter()
        .filter(|d| {
            let fs = d.file_system().to_string_lossy();
            let mount = d.mount_point().to_string_lossy();
            !matches!(fs.as_ref(), "squashfs" | "overlay" | "tmpfs" | "efivarfs")
                && !mount.starts_with("/snap/")
                && !mount.starts_with("/var/snap/")
                && d.total_space() > 0
        })
        .map(|d| DiskInfo {
            name: d.name().to_string_lossy().into_owned(),
            mount_point: d.mount_point().to_string_lossy().into_owned(),
            file_system: d.file_system().to_string_lossy().into_owned(),
            total: d.total_space(),
            available: d.available_space(),
            removable: d.is_removable(),
        })
        .collect();
    list.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    list.dedup_by(|a, b| a.name == b.name && a.total == b.total);
    list
}

/// Nombre legible: `comm` está truncado a 15 caracteres y en apps Chromium/Electron
/// vale "MainThread"; en esos casos se usa el nombre del ejecutable.
fn display_name(p: &sysinfo::Process) -> String {
    let comm = p.name().to_string_lossy();
    let generic = comm.len() >= 15 || matches!(comm.as_ref(), "MainThread" | "exe");
    if generic {
        let from_cmd = p
            .cmd()
            .first()
            .and_then(|c| std::path::Path::new(c).file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let from_exe = p
            .exe()
            .and_then(|e| e.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        if let Some(name) = from_cmd.or(from_exe).filter(|n| !n.is_empty()) {
            return name;
        }
    }
    comm.into_owned()
}

/// Lista de procesos con uso de CPU calculado entre dos llamadas consecutivas.
///
/// La lista se construye al pedirla por primera vez y se puede soltar con
/// [`ProcessTracker::release`] cuando no hay interfaz que la muestre.
pub struct ProcessTracker {
    sampler: Option<ProcessSampler>,
    own_uid: u32,
    own_pid: u32,
}

/// Estado caro (una entrada por proceso) que solo vive mientras se consulta.
struct ProcessSampler {
    system: System,
    users: Users,
    user_names: HashMap<u32, String>,
    last_refresh: Instant,
}

/// sysinfo deja abierto el `stat` de cada proceso entre refrescos (cientos de
/// descriptores); con límite 0 lo abre y lo cierra en cada lectura.
fn disable_stat_cache() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        sysinfo::set_open_files_limit(0);
    });
}

impl ProcessSampler {
    /// El uso de CPU sale de la diferencia entre dos refrescos: al (re)construir
    /// se hace uno y se espera el mínimo, para que la primera lista ya traiga CPU.
    fn new() -> Self {
        disable_stat_cache();
        let mut sampler = Self {
            system: System::new(),
            users: Users::new_with_refreshed_list(),
            user_names: HashMap::new(),
            last_refresh: Instant::now(),
        };
        sampler.rebuild_user_cache();
        sampler.refresh();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        sampler
    }

    fn rebuild_user_cache(&mut self) {
        self.user_names = self
            .users
            .iter()
            .map(|u| (**u.id(), u.name().to_owned()))
            .collect();
    }

    fn refresh(&mut self) {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                // sysinfo incluye los hilos por defecto: leería cada
                // `/proc/<pid>/task/<tid>`; el número de hilos se lee aparte.
                .without_tasks()
                .with_user(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet),
        );
    }

    fn snapshot(&mut self, own_uid: u32) -> Vec<ProcessInfo> {
        let elapsed = self.last_refresh.elapsed().as_secs_f64();
        self.last_refresh = Instant::now();
        self.refresh();

        let cores = self.system.cpus().len().max(1) as f32;
        let mut unknown_uid = false;

        let processes: Vec<ProcessInfo> = self
            .system
            .processes()
            .values()
            // Los hilos del núcleo no son programas del usuario.
            .filter(|p| p.thread_kind().is_none())
            .map(|p| {
                let uid = p.user_id().map(|u| **u);
                let user = match uid.and_then(|u| self.user_names.get(&u)) {
                    Some(name) => name.clone(),
                    None => {
                        unknown_uid |= uid.is_some();
                        uid.map(|u| u.to_string()).unwrap_or_else(|| "?".into())
                    }
                };
                let disk = p.disk_usage();
                let command = p
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" ");
                let pid = p.pid().as_u32();
                ProcessInfo {
                    pid,
                    parent_pid: p.parent().map(|pp| pp.as_u32()),
                    name: display_name(p),
                    user,
                    cpu: (p.cpu_usage() / cores).clamp(0.0, 100.0),
                    memory: p.memory(),
                    disk_read_bps: per_second(disk.read_bytes, elapsed),
                    disk_write_bps: per_second(disk.written_bytes, elapsed),
                    threads: procfs::thread_count(pid).unwrap_or(1).max(1),
                    status: p.status().to_string(),
                    command,
                    exe: p.exe().map(|e| e.to_string_lossy().into_owned()),
                    start_time: p.start_time(),
                    owned: uid == Some(own_uid),
                }
            })
            .collect();

        if unknown_uid {
            self.users.refresh();
            self.rebuild_user_cache();
        }
        processes
    }
}

impl ProcessTracker {
    pub fn new() -> Self {
        Self {
            sampler: None,
            // SAFETY: getuid no tiene precondiciones ni puede fallar.
            own_uid: unsafe { libc::getuid() },
            own_pid: std::process::id(),
        }
    }

    pub fn snapshot(&mut self) -> Vec<ProcessInfo> {
        self.sampler
            .get_or_insert_with(ProcessSampler::new)
            .snapshot(self.own_uid)
    }

    /// Suelta la lista de procesos; la siguiente consulta la reconstruye.
    pub fn release(&mut self) {
        self.sampler = None;
    }

    /// Envía una señal a un proceso. No se escalan privilegios: un proceso de
    /// otro usuario devuelve `PermissionDenied`, que la UI explica.
    pub fn signal(&self, pid: u32, mode: KillMode) -> AppResult<()> {
        if pid <= 1 || pid == self.own_pid {
            return Err(AppError::InvalidInput(format!(
                "no se permite señalizar el PID {pid}"
            )));
        }
        let pid_t = libc::pid_t::try_from(pid)
            .map_err(|_| AppError::InvalidInput("PID fuera de rango".into()))?;
        let signal = match mode {
            KillMode::Terminate => libc::SIGTERM,
            KillMode::Kill => libc::SIGKILL,
        };
        // SAFETY: kill(2) solo recibe enteros validados; no hay punteros implicados.
        let rc = unsafe { libc::kill(pid_t, signal) };
        if rc == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        Err(match err.raw_os_error() {
            Some(libc::EPERM) => AppError::PermissionDenied(format!(
                "el proceso {pid} pertenece a otro usuario; finalízalo desde Servicios o con sudo"
            )),
            Some(libc::ESRCH) => AppError::NotFound(format!("el proceso {pid} ya no existe")),
            _ => AppError::Io(err),
        })
    }
}

impl Default for ProcessTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_ifaces() {
        assert!(is_virtual_iface("lo"));
        assert!(is_virtual_iface("veth1a2b"));
        assert!(is_virtual_iface("br-3f2a"));
        assert!(!is_virtual_iface("wlp3s0"));
        assert!(!is_virtual_iface("enp4s0"));
        assert!(!is_virtual_iface("tailscale0"));
    }

    #[test]
    fn process_list_is_lazy_and_rebuilds_after_release() {
        let mut tracker = ProcessTracker::new();
        assert!(tracker.sampler.is_none());
        let own = std::process::id();
        for _ in 0..2 {
            let list = tracker.snapshot();
            let me = list
                .iter()
                .find(|p| p.pid == own)
                .expect("el propio proceso");
            assert!(me.threads >= 1);
            // Sin hilos en la lista: cada entrada es un proceso.
            let pids: std::collections::HashSet<u32> = list.iter().map(|p| p.pid).collect();
            assert_eq!(pids.len(), list.len());
            tracker.release();
            assert!(tracker.sampler.is_none());
        }
    }

    #[test]
    fn rates() {
        assert_eq!(per_second(2000, 2.0), 1000);
        assert_eq!(per_second(100, 0.0), 0);
    }
}

#[cfg(test)]
mod live_tests {
    /// Prueba contra el hardware real: `cargo test -- --ignored --nocapture sampler`.
    #[test]
    #[ignore]
    fn sampler_reports_disks_and_gpus() {
        let mut m = super::PerformanceMonitor::new();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let s = m.sample(true);
        for d in &s.disks {
            println!(
                "{} {} {} {}B r={} w={} act={:.1}% {:?}",
                d.name,
                d.kind,
                d.model,
                d.size_bytes,
                d.read_bps,
                d.write_bps,
                d.active_pct,
                d.mounts
            );
        }
        for g in &s.gpus {
            println!("{:?}", g);
        }
        assert!(!s.disks.is_empty());
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    #[test]
    #[ignore = "mide el coste de una muestra: cargo test bench_sample -- --ignored --nocapture"]
    fn bench_sample() {
        let mut m = PerformanceMonitor::new();
        m.sample(true);
        let t = Instant::now();
        for _ in 0..20 {
            m.sample(false);
        }
        println!(
            "muestra sin detalle: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
        let t = Instant::now();
        for _ in 0..20 {
            m.gpus.sample(true);
        }
        println!("  gpu: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        let t = Instant::now();
        for _ in 0..20 {
            m.system
                .refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage().with_frequency());
        }
        println!(
            "  cpu+frecuencia: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
        let t = Instant::now();
        for _ in 0..20 {
            m.system
                .refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage());
        }
        println!(
            "  cpu sin frecuencia: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
        let t = Instant::now();
        for _ in 0..20 {
            m.disks.sample(1.0);
        }
        println!(
            "  discos: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
        let t = Instant::now();
        for _ in 0..20 {
            m.networks.refresh(true);
            m.system.refresh_memory();
        }
        println!(
            "  red+memoria: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
    }
}
