//! Motor de alertas: decide cuándo avisar (lógica pura y testeable).
//! El envío de la notificación lo hace la capa de Tauri.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::app::settings::AlertSettings;
use crate::domain::performance::PerformanceSample;

const COOLDOWN: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub key: String,
    pub title: String,
    pub body: String,
}

#[derive(Default)]
pub struct AlertEngine {
    cpu_high_since: Option<Instant>,
    last_fired: HashMap<String, Instant>,
    known_failed: Option<HashSet<String>>,
    known_exposed: Option<HashSet<u16>>,
    known_io_errors: HashMap<String, u32>,
    known_health: Option<crate::app::disks::HealthEvents>,
    last_backup_alert: Option<Instant>,
    last_updates_alert: Option<Instant>,
}

const DAY: Duration = Duration::from_secs(86_400);
const STALE_BACKUP_MS: u64 = 7 * 86_400_000;

impl AlertEngine {
    fn fire(&mut self, now: Instant, key: String, title: String, body: String) -> Option<Alert> {
        // Una entrada vencida ya no silencia nada: se descarta para no acumular
        // claves (puertos, servicios…) mientras la app siga en la bandeja.
        self.last_fired
            .retain(|_, t| now.duration_since(*t) < COOLDOWN);
        if self.last_fired.contains_key(&key) {
            return None;
        }
        self.last_fired.insert(key.clone(), now);
        Some(Alert { key, title, body })
    }

    pub fn on_sample(
        &mut self,
        s: &PerformanceSample,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Vec<Alert> {
        if !cfg.enabled {
            return Vec::new();
        }
        let mut out = Vec::new();

        if s.cpu_total >= cfg.cpu_percent {
            let since = *self.cpu_high_since.get_or_insert(now);
            if now.duration_since(since) >= Duration::from_secs(cfg.cpu_seconds) {
                out.extend(self.fire(
                    now,
                    "cpu".into(),
                    "CPU al límite".into(),
                    format!(
                        "La CPU lleva más de {} s por encima del {:.0} % (ahora {:.0} %).",
                        cfg.cpu_seconds, cfg.cpu_percent, s.cpu_total
                    ),
                ));
            }
        } else {
            self.cpu_high_since = None;
        }

        let mem = if s.mem_total > 0 {
            s.mem_used as f32 / s.mem_total as f32 * 100.0
        } else {
            0.0
        };
        if mem >= cfg.memory_percent {
            out.extend(self.fire(
                now,
                "mem".into(),
                "Memoria casi llena".into(),
                format!("La RAM está al {mem:.0} %. Revisa la pestaña Procesos."),
            ));
        }

        for g in &s.gpus {
            if let Some(t) = g.temperature_c.filter(|t| *t >= cfg.gpu_temperature_c) {
                out.extend(self.fire(
                    now,
                    format!("gpu-temp-{}", g.index),
                    "GPU muy caliente".into(),
                    format!("{} está a {t} °C.", g.name),
                ));
            }
        }
        out
    }

    /// Volúmenes con poco espacio: (punto de montaje, % libre).
    pub fn on_disks(
        &mut self,
        volumes: &[(String, f32)],
        cfg: &AlertSettings,
        now: Instant,
    ) -> Vec<Alert> {
        if !cfg.enabled {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (mount, free) in volumes.iter().filter(|(_, f)| *f < cfg.disk_free_percent) {
            out.extend(self.fire(
                now,
                format!("disk-{mount}"),
                "Poco espacio en disco".into(),
                format!(
                    "{mount} solo tiene un {free:.0} % libre. Prueba Mantenimiento → Limpieza."
                ),
            ));
        }
        out
    }

    /// Servicios que pasan a «failed». El primer recuento solo establece la base.
    pub fn on_failed_services(
        &mut self,
        failed: HashSet<String>,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Vec<Alert> {
        let previous = self.known_failed.replace(failed.clone());
        if !cfg.enabled || !cfg.failed_services {
            return Vec::new();
        }
        let Some(previous) = previous else {
            return Vec::new();
        };
        let mut new: Vec<_> = failed.difference(&previous).cloned().collect();
        new.sort();
        new.into_iter()
            .filter_map(|unit| {
                self.fire(
                    now,
                    format!("failed-{unit}"),
                    "Un servicio ha fallado".into(),
                    format!("{unit} ha pasado a estado de error."),
                )
            })
            .collect()
    }

    /// Puertos nuevos accesibles desde la red.
    pub fn on_exposed_ports(
        &mut self,
        ports: HashSet<u16>,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Vec<Alert> {
        let previous = self.known_exposed.replace(ports.clone());
        if !cfg.enabled || !cfg.new_exposed_ports {
            return Vec::new();
        }
        let Some(previous) = previous else {
            return Vec::new();
        };
        let mut new: Vec<_> = ports.difference(&previous).copied().collect();
        new.sort_unstable();
        new.into_iter()
            .filter_map(|p| {
                self.fire(
                    now,
                    format!("port-{p}"),
                    "Nuevo puerto abierto a la red".into(),
                    format!("Algo empezó a escuchar en el puerto {p} en todas las interfaces."),
                )
            })
            .collect()
    }

    /// Errores de E/S nuevos por disco (o ya presentes al arrancar la app).
    pub fn on_disk_io(
        &mut self,
        counts: &HashMap<String, u32>,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Vec<Alert> {
        let mut out = Vec::new();
        for (dev, n) in counts {
            let before = self.known_io_errors.insert(dev.clone(), *n).unwrap_or(0);
            if cfg.enabled && cfg.disk_errors && *n > before {
                out.extend(self.fire(
                    now,
                    format!("io-{dev}"),
                    format!("El disco {dev} tiene errores de lectura"),
                    format!(
                        "{n} error(es) desde que encendiste el equipo. Puede estar fallando: copia lo importante (Discos → Rescatar datos)."
                    ),
                ));
            }
        }
        out
    }

    /// Reparaciones de Btrfs y avisos de smartd nuevos desde la última comprobación.
    pub fn on_disk_health(
        &mut self,
        ev: &crate::app::disks::HealthEvents,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Vec<Alert> {
        let before = self.known_health.replace(ev.clone()).unwrap_or_default();
        if !cfg.enabled || !cfg.disk_errors {
            return Vec::new();
        }
        let mut out = Vec::new();
        if ev.btrfs_unrepaired > before.btrfs_unrepaired {
            out.extend(self.fire(
                now,
                "io-btrfs-unrepaired".into(),
                "Btrfs no pudo reparar datos".into(),
                format!(
                    "{} bloque(s) dañado(s) sin copia buena. Revisa los repositorios del disco (git fsck) y recupera lo afectado con git fetch.",
                    ev.btrfs_unrepaired - before.btrfs_unrepaired
                ),
            ));
        }
        if ev.btrfs_repaired > before.btrfs_repaired {
            out.extend(self.fire(
                now,
                "io-btrfs-repaired".into(),
                "Btrfs reparó datos automáticamente".into(),
                format!(
                    "{} bloque(s) dañado(s) se recuperaron con la copia DUP. Tus datos están bien, pero el disco sigue perdiendo sectores: haz push de tus repositorios.",
                    ev.btrfs_repaired - before.btrfs_repaired
                ),
            ));
        }
        if ev.smart_warnings.len() > before.smart_warnings.len() {
            let last = ev.smart_warnings.last().cloned().unwrap_or_default();
            out.extend(self.fire(
                now,
                "io-smart".into(),
                "La salud de un disco empeoró (SMART)".into(),
                last,
            ));
        }
        out
    }

    /// Copia de seguridad configurada pero antigua o fallida (máx. un aviso al día).
    pub fn on_backup(
        &mut self,
        last: Option<&crate::app::backup::LastRun>,
        now_ms: u64,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Option<Alert> {
        if !cfg.enabled
            || !cfg.stale_backup
            || self
                .last_backup_alert
                .is_some_and(|t| now.duration_since(t) < DAY)
        {
            return None;
        }
        let body = match last {
            Some(l) if l.attempt_ms > 0 && !l.ok => format!("La última copia falló: {}", l.message),
            Some(l)
                if l.last_ok_ms > 0 && now_ms.saturating_sub(l.last_ok_ms) > STALE_BACKUP_MS =>
            {
                format!(
                    "La última copia correcta es de hace {} días.",
                    now_ms.saturating_sub(l.last_ok_ms) / 86_400_000
                )
            }
            None => "Las copias están configuradas pero aún no se ha hecho ninguna.".into(),
            _ => return None,
        };
        self.last_backup_alert = Some(now);
        Some(Alert {
            key: "backup".into(),
            title: "Revisa tus copias de seguridad".into(),
            body,
        })
    }

    /// Actualizaciones de seguridad pendientes (máx. un aviso al día).
    pub fn on_updates(
        &mut self,
        security: usize,
        total: usize,
        cfg: &AlertSettings,
        now: Instant,
    ) -> Option<Alert> {
        if !cfg.enabled
            || !cfg.check_updates
            || security == 0
            || self
                .last_updates_alert
                .is_some_and(|t| now.duration_since(t) < DAY)
        {
            return None;
        }
        self.last_updates_alert = Some(now);
        Some(Alert {
            key: "updates".into(),
            title: format!("{security} actualización(es) de seguridad"),
            body: format!(
                "Hay {total} actualizaciones pendientes, {security} de seguridad. Instálalas desde Actualizaciones."
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_io_and_backup_alerts() {
        let mut e = AlertEngine::default();
        let cfg = AlertSettings::default();
        let now = Instant::now();
        let mut c = HashMap::new();
        c.insert("sda".to_owned(), 7);
        assert_eq!(
            e.on_disk_io(&c, &cfg, now).len(),
            1,
            "errores ya presentes al arrancar"
        );
        assert!(
            e.on_disk_io(&c, &cfg, now).is_empty(),
            "sin errores nuevos no se repite"
        );
        let old = crate::app::backup::LastRun {
            attempt_ms: 1,
            ok: true,
            last_ok_ms: 1,
            ..Default::default()
        };
        assert!(
            e.on_backup(Some(&old), 10 * 86_400_000, &cfg, now)
                .is_some()
        );
        assert!(
            e.on_backup(Some(&old), 10 * 86_400_000, &cfg, now)
                .is_none(),
            "una vez al día"
        );
        assert!(e.on_updates(0, 5, &cfg, now).is_none());
        assert!(e.on_updates(2, 5, &cfg, now).is_some());
    }

    fn sample(cpu: f32, mem_used: u64) -> PerformanceSample {
        PerformanceSample {
            timestamp_ms: 0,
            cpu_total: cpu,
            cpu_per_core: vec![],
            cpu_freq_mhz: 0,
            mem_used,
            mem_total: 100,
            mem_available: 0,
            swap_used: 0,
            swap_total: 0,
            net_rx_bps: 0,
            net_tx_bps: 0,
            disk_read_bps: 0,
            disk_write_bps: 0,
            disks: vec![],
            gpus: vec![],
            load_avg: [0.0; 3],
            uptime_secs: 0,
        }
    }

    #[test]
    fn cpu_needs_sustained_load_and_respects_cooldown() {
        let cfg = AlertSettings {
            cpu_seconds: 10,
            ..Default::default()
        };
        let mut e = AlertEngine::default();
        let t0 = Instant::now();
        assert!(e.on_sample(&sample(95.0, 10), &cfg, t0).is_empty());
        assert_eq!(
            e.on_sample(&sample(95.0, 10), &cfg, t0 + Duration::from_secs(11))
                .len(),
            1
        );
        assert!(
            e.on_sample(&sample(95.0, 10), &cfg, t0 + Duration::from_secs(20))
                .is_empty(),
            "cooldown"
        );
        // Una bajada reinicia el contador.
        assert!(
            e.on_sample(&sample(20.0, 10), &cfg, t0 + Duration::from_secs(21))
                .is_empty()
        );
    }

    #[test]
    fn expired_cooldowns_are_pruned() {
        let mut e = AlertEngine::default();
        let t0 = Instant::now();
        assert!(
            e.fire(t0, "port-1".into(), "t".into(), "b".into())
                .is_some()
        );
        assert!(
            e.fire(t0 + COOLDOWN, "port-2".into(), "t".into(), "b".into())
                .is_some()
        );
        assert_eq!(e.last_fired.len(), 1);
        assert!(e.last_fired.contains_key("port-2"));
    }

    #[test]
    fn memory_alert() {
        let mut e = AlertEngine::default();
        let alerts = e.on_sample(&sample(1.0, 95), &AlertSettings::default(), Instant::now());
        assert_eq!(alerts[0].key, "mem");
    }

    #[test]
    fn failed_services_baseline_then_diff() {
        let cfg = AlertSettings::default();
        let mut e = AlertEngine::default();
        let now = Instant::now();
        assert!(
            e.on_failed_services(["a.service".to_owned()].into(), &cfg, now)
                .is_empty(),
            "primera vez = base"
        );
        let new = e.on_failed_services(
            ["a.service".to_owned(), "b.service".to_owned()].into(),
            &cfg,
            now,
        );
        assert_eq!(new.len(), 1);
        assert!(new[0].body.contains("b.service"));
    }

    #[test]
    fn disabled_alerts_are_silent() {
        let cfg = AlertSettings {
            enabled: false,
            ..Default::default()
        };
        let mut e = AlertEngine::default();
        assert!(
            e.on_sample(&sample(100.0, 100), &cfg, Instant::now())
                .is_empty()
        );
        assert!(
            e.on_disks(&[("/".into(), 1.0)], &cfg, Instant::now())
                .is_empty()
        );
    }
}
