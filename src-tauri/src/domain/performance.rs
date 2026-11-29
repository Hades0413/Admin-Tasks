use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceSample {
    pub timestamp_ms: u64,
    pub cpu_total: f32,
    pub cpu_per_core: Vec<f32>,
    pub cpu_freq_mhz: u64,
    pub mem_used: u64,
    pub mem_total: u64,
    pub mem_available: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub disks: Vec<DiskIoSample>,
    pub gpus: Vec<GpuSample>,
    pub load_avg: [f64; 3],
    pub uptime_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub hostname: String,
    pub os: String,
    pub kernel: String,
    pub arch: String,
    pub cpu_brand: String,
    pub physical_cores: Option<usize>,
    pub logical_cores: usize,
    pub boot_time: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub total: u64,
    pub available: u64,
    pub removable: bool,
}

/// E/S de un disco físico (equivalente a "Disco 0", "Disco 1"… en Windows).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskIoSample {
    pub name: String,
    pub model: String,
    /// "SSD NVMe", "SSD", "HDD" o "USB".
    pub kind: String,
    pub size_bytes: u64,
    pub read_bps: u64,
    pub write_bps: u64,
    /// % del tiempo con E/S en curso ("tiempo activo").
    pub active_pct: f32,
    /// Puntos de montaje de sus particiones (vacío si no está montado).
    pub mounts: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSample {
    pub index: u32,
    pub name: String,
    pub vendor: String,
    pub utilization: Option<f32>,
    pub memory_utilization: Option<f32>,
    pub mem_used: Option<u64>,
    pub mem_total: Option<u64>,
    pub temperature_c: Option<u32>,
    pub power_w: Option<f32>,
    pub encoder: Option<f32>,
    pub decoder: Option<f32>,
    pub clock_mhz: Option<u32>,
}
