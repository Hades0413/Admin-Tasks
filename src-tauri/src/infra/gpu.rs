//! Métricas de GPU.
//!
//! - NVIDIA: NVML (`libnvidia-ml.so`, cargada en tiempo de ejecución; si el
//!   driver no está instalado simplemente no hay GPUs NVIDIA).
//! - AMD: sysfs del driver amdgpu (`gpu_busy_percent`, `mem_info_vram_*`).
//! - Intel/otras: se listan con su driver aunque no expongan uso.

use std::fs;
use std::path::{Path, PathBuf};

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};

use crate::domain::performance::GpuSample;

const VENDOR_NVIDIA: &str = "0x10de";
const VENDOR_AMD: &str = "0x1002";
const VENDOR_INTEL: &str = "0x8086";

pub struct GpuMonitor {
    nvml: Option<Nvml>,
    /// Nombres de las GPU NVIDIA (no cambian: se consultan una vez).
    nvml_names: Vec<String>,
    /// Datos caros de NVML (consumo ~5 ms, frecuencia, codificador): se
    /// refrescan cada [`SLOW_EVERY`] muestras detalladas y entretanto se reutilizan.
    slow: Vec<SlowFields>,
    tick: u32,
    sysfs_cards: Vec<PathBuf>,
}

const SLOW_EVERY: u32 = 3;

#[derive(Clone, Copy, Default)]
struct SlowFields {
    power_w: Option<f32>,
    encoder: Option<f32>,
    decoder: Option<f32>,
    clock_mhz: Option<u32>,
}

impl GpuMonitor {
    pub fn new() -> Self {
        let nvml = match Nvml::init() {
            Ok(n) => Some(n),
            Err(err) => {
                tracing::debug!("NVML no disponible: {err}");
                None
            }
        };
        let has_nvml = nvml
            .as_ref()
            .and_then(|n| n.device_count().ok())
            .is_some_and(|c| c > 0);
        let sysfs_cards = drm_cards()
            .into_iter()
            .filter(|card| {
                let vendor = read_trim(&card.join("device/vendor")).unwrap_or_default();
                // Las NVIDIA ya las cubre NVML (evita duplicados).
                !(has_nvml && vendor == VENDOR_NVIDIA)
            })
            .collect();
        let nvml_names: Vec<String> = nvml
            .as_ref()
            .map(|n| {
                (0..n.device_count().unwrap_or(0))
                    .map(|i| {
                        n.device_by_index(i)
                            .and_then(|d| d.name())
                            .unwrap_or_else(|_| "GPU NVIDIA".into())
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            slow: vec![SlowFields::default(); nvml_names.len()],
            tick: 0,
            nvml,
            nvml_names,
            sysfs_cards,
        }
    }

    /// `detail = false`: solo uso, memoria y temperatura (historial y alertas);
    /// el resto (consumo, codificador, frecuencia) cuesta varias consultas a
    /// NVML y solo se pide con la pestaña Rendimiento a la vista.
    pub fn sample(&mut self, detail: bool) -> Vec<GpuSample> {
        let mut out = self.sample_nvml(detail);
        let offset = out.len() as u32;
        out.extend(
            self.sysfs_cards
                .iter()
                .enumerate()
                .map(|(i, card)| sample_sysfs(offset + i as u32, card)),
        );
        out
    }

    fn sample_nvml(&mut self, detail: bool) -> Vec<GpuSample> {
        let Some(nvml) = &self.nvml else {
            return Vec::new();
        };
        let refresh_slow = detail && self.tick.is_multiple_of(SLOW_EVERY);
        if detail {
            self.tick = self.tick.wrapping_add(1);
        } else {
            self.tick = 0;
        }
        let names = &self.nvml_names;
        let slow = &mut self.slow;
        (0..names.len() as u32)
            .filter_map(|i| {
                let d = nvml.device_by_index(i).ok()?;
                let util = d.utilization_rates().ok();
                let mem = d.memory_info().ok();
                if refresh_slow {
                    slow[i as usize] = SlowFields {
                        power_w: d.power_usage().ok().map(|mw| mw as f32 / 1000.0),
                        encoder: d.encoder_utilization().ok().map(|e| e.utilization as f32),
                        decoder: d.decoder_utilization().ok().map(|e| e.utilization as f32),
                        clock_mhz: d.clock_info(Clock::Graphics).ok(),
                    };
                }
                let s = if detail {
                    slow[i as usize]
                } else {
                    SlowFields::default()
                };
                Some(GpuSample {
                    index: i,
                    name: names[i as usize].clone(),
                    vendor: "NVIDIA".into(),
                    utilization: util.as_ref().map(|u| u.gpu as f32),
                    memory_utilization: util.as_ref().map(|u| u.memory as f32),
                    mem_used: mem.as_ref().map(|m| m.used),
                    mem_total: mem.as_ref().map(|m| m.total),
                    temperature_c: d.temperature(TemperatureSensor::Gpu).ok(),
                    power_w: s.power_w,
                    encoder: s.encoder,
                    decoder: s.decoder,
                    clock_mhz: s.clock_mhz,
                })
            })
            .collect()
    }
}

impl Default for GpuMonitor {
    fn default() -> Self {
        Self::new()
    }
}

/// `/sys/class/drm/cardN` (sin conectores como `card1-HDMI-A-1`).
fn drm_cards() -> Vec<PathBuf> {
    let mut cards: Vec<PathBuf> = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("card"))
                .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    cards.sort();
    cards
}

fn read_trim(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trim(path)?.parse().ok()
}

fn sample_sysfs(index: u32, card: &Path) -> GpuSample {
    let dev = card.join("device");
    let vendor_id = read_trim(&dev.join("vendor")).unwrap_or_default();
    let vendor = match vendor_id.as_str() {
        VENDOR_AMD => "AMD",
        VENDOR_INTEL => "Intel",
        VENDOR_NVIDIA => "NVIDIA",
        _ => "Desconocido",
    };
    let driver = fs::read_link(dev.join("driver"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    // Temperatura del primer sensor hwmon (milígrados).
    let temperature_c = fs::read_dir(dev.join("hwmon"))
        .ok()
        .and_then(|mut d| d.next())
        .and_then(|e| e.ok())
        .and_then(|e| read_u64(&e.path().join("temp1_input")))
        .map(|m| (m / 1000) as u32);

    GpuSample {
        index,
        name: if driver.is_empty() {
            format!("GPU {vendor}")
        } else {
            format!("GPU {vendor} ({driver})")
        },
        vendor: vendor.into(),
        utilization: read_u64(&dev.join("gpu_busy_percent")).map(|v| v as f32),
        memory_utilization: read_u64(&dev.join("mem_busy_percent")).map(|v| v as f32),
        mem_used: read_u64(&dev.join("mem_info_vram_used")),
        mem_total: read_u64(&dev.join("mem_info_vram_total")),
        temperature_c,
        power_w: None,
        encoder: None,
        decoder: None,
        clock_mhz: None,
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "coste de cada consulta NVML: cargo test bench_nvml -- --ignored --nocapture"]
    fn bench_nvml() {
        let Ok(n) = Nvml::init() else { return };
        let d = n.device_by_index(0).unwrap();
        macro_rules! t {
            ($name:expr, $e:expr) => {{
                let s = Instant::now();
                for _ in 0..10 {
                    let _ = $e;
                }
                println!("{:>12}: {:.2} ms", $name, s.elapsed().as_secs_f64() * 100.0);
            }};
        }
        t!("handle", n.device_by_index(0));
        t!("util", d.utilization_rates());
        t!("memoria", d.memory_info());
        t!("temp", d.temperature(TemperatureSensor::Gpu));
        t!("consumo", d.power_usage());
        t!("encoder", d.encoder_utilization());
        t!("decoder", d.decoder_utilization());
        t!("reloj", d.clock_info(Clock::Graphics));
    }
}
