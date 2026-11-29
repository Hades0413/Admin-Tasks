//! Diagnóstico de solo lectura del sistema (sin privilegios).

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde::Serialize;

use crate::app::security::checks::system::parse_updates_available;
use crate::domain::service::ServiceScope;
use crate::error::AppResult;
use crate::infra::{journal, sysmon, systemd::SystemdClient};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DiagStatus {
    Ok,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticItem {
    pub id: &'static str,
    pub title: &'static str,
    pub status: DiagStatus,
    pub summary: String,
    pub details: Vec<String>,
    /// Acción que lo resuelve: id de tarea de mantenimiento o "cleanup".
    pub action: Option<&'static str>,
    pub action_label: Option<&'static str>,
}

fn item(
    id: &'static str,
    title: &'static str,
    status: DiagStatus,
    summary: impl Into<String>,
) -> DiagnosticItem {
    DiagnosticItem {
        id,
        title,
        status,
        summary: summary.into(),
        details: Vec::new(),
        action: None,
        action_label: None,
    }
}

impl DiagnosticItem {
    fn details(mut self, d: Vec<String>) -> Self {
        self.details = d;
        self
    }
    fn action(mut self, action: &'static str, label: &'static str) -> Self {
        self.action = Some(action);
        self.action_label = Some(label);
        self
    }
}

pub async fn run(systemd: &SystemdClient) -> AppResult<Vec<DiagnosticItem>> {
    let (services, ntp, kernel) = tokio::join!(
        systemd.list_services(ServiceScope::System),
        systemd.ntp_synchronized(),
        journal::kernel_errors()
    );
    let mut out = tokio::task::spawn_blocking(local_checks).await?;

    // Servicios fallidos
    let failed: Vec<String> = services
        .unwrap_or_default()
        .into_iter()
        .filter(|u| u.active_state == "failed")
        .map(|u| format!("{} — {}", u.name, u.description))
        .collect();
    out.push(if failed.is_empty() {
        item(
            "failed-services",
            "Servicios con error",
            DiagStatus::Ok,
            "Ningún servicio del sistema ha fallado",
        )
    } else {
        item(
            "failed-services",
            "Servicios con error",
            DiagStatus::Warning,
            format!("{} servicios en estado «failed»", failed.len()),
        )
        .details(failed)
        .action("reset-failed", "Reiniciar estado")
    });

    // NTP
    out.push(match ntp {
        Ok(true) => item(
            "ntp",
            "Hora sincronizada (NTP)",
            DiagStatus::Ok,
            "El reloj está sincronizado",
        ),
        Ok(false) => item(
            "ntp",
            "Hora sincronizada (NTP)",
            DiagStatus::Warning,
            "El reloj no está sincronizado: puede romper TLS, tokens JWT y 2FA",
        ),
        Err(_) => item(
            "ntp",
            "Hora sincronizada (NTP)",
            DiagStatus::Info,
            "No se pudo consultar timedated",
        ),
    });

    // Errores del kernel relevantes (de tu script: I/O, sistemas de archivos, NVMe, ATA)
    const PATTERNS: &[&str] = &[
        "I/O error",
        "EXT4-fs error",
        "EXT4-fs warning",
        "XFS",
        "BTRFS",
        "read-only",
        "SQUASHFS error",
        "blk_update_request",
        "ata",
        "nvme",
        "Hardware Error",
        "MCE",
    ];
    out.push(match kernel {
        Ok(lines) => {
            let relevant: Vec<String> = lines
                .into_iter()
                .filter(|l| PATTERNS.iter().any(|p| l.contains(p)))
                .rev()
                .take(30)
                .collect();
            if relevant.is_empty() {
                item(
                    "kernel-errors",
                    "Errores de disco en el kernel",
                    DiagStatus::Ok,
                    "Sin errores de E/S ni de sistemas de archivos en este arranque",
                )
            } else {
                item(
                    "kernel-errors",
                    "Errores de disco en el kernel",
                    DiagStatus::Error,
                    format!(
                        "{} mensajes de error de disco/sistema de archivos",
                        relevant.len()
                    ),
                )
                .details(relevant)
            }
        }
        Err(_) => item(
            "kernel-errors",
            "Errores de disco en el kernel",
            DiagStatus::Info,
            "No se pudo leer el journal del kernel",
        ),
    });

    let rank = |s: DiagStatus| match s {
        DiagStatus::Error => 0,
        DiagStatus::Warning => 1,
        DiagStatus::Info => 2,
        DiagStatus::Ok => 3,
    };
    out.sort_by_key(|i| rank(i.status));
    Ok(out)
}

fn local_checks() -> Vec<DiagnosticItem> {
    let mut out = Vec::new();
    let status = fs::read_to_string("/var/lib/dpkg/status").unwrap_or_default();

    // dpkg: paquetes a medio instalar
    let broken: Vec<String> = status
        .split("\n\n")
        .filter_map(|b| {
            let st = b.lines().find_map(|l| l.strip_prefix("Status: "))?;
            let bad = [
                "half-installed",
                "half-configured",
                "unpacked",
                "triggers-awaited",
                "reinstreq",
            ]
            .iter()
            .any(|s| st.contains(s));
            bad.then(|| {
                b.lines()
                    .find_map(|l| l.strip_prefix("Package: "))
                    .unwrap_or("?")
                    .to_owned()
            })
        })
        .collect();
    out.push(if broken.is_empty() {
        item(
            "dpkg",
            "Estado de paquetes (dpkg)",
            DiagStatus::Ok,
            "Sin paquetes rotos ni a medio instalar",
        )
    } else {
        item(
            "dpkg",
            "Estado de paquetes (dpkg)",
            DiagStatus::Error,
            format!("{} paquetes a medio instalar o configurar", broken.len()),
        )
        .details(broken)
        .action("dpkg-repair", "Reparar")
    });

    // Configuraciones residuales
    let residual = status.matches("Status: deinstall ok config-files").count();
    out.push(if residual == 0 {
        item(
            "residual",
            "Configuraciones residuales",
            DiagStatus::Ok,
            "No hay restos de paquetes desinstalados",
        )
    } else {
        item(
            "residual",
            "Configuraciones residuales",
            DiagStatus::Info,
            format!("{residual} paquetes desinstalados dejaron su configuración"),
        )
        .action("cleanup", "Limpiar")
    });

    // Lock de apt/dpkg
    out.push(apt_lock_check());

    // Espacio e inodos
    let mut full = Vec::new();
    for d in sysmon::disks() {
        let used_pct = if d.total > 0 {
            100.0 - d.available as f64 / d.total as f64 * 100.0
        } else {
            0.0
        };
        if used_pct >= 90.0 {
            full.push(format!(
                "{} al {:.0} % ({} libres)",
                d.mount_point,
                used_pct,
                human(d.available)
            ));
        }
        if let Some(inodes) = inode_usage(&d.mount_point).filter(|p| *p >= 90.0) {
            full.push(format!("{}: inodos al {inodes:.0} %", d.mount_point));
        }
    }
    out.push(if full.is_empty() {
        item(
            "disk-space",
            "Espacio en disco",
            DiagStatus::Ok,
            "Todos los volúmenes por debajo del 90 %",
        )
    } else {
        item(
            "disk-space",
            "Espacio en disco",
            DiagStatus::Warning,
            "Volúmenes casi llenos",
        )
        .details(full)
        .action("cleanup", "Liberar espacio")
    });

    // Swap
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |key: &str| {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| v.split_whitespace().next())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    let (swap_total, swap_free) = (kb("SwapTotal:"), kb("SwapFree:"));
    out.push(if swap_total == 0 {
        item(
            "swap",
            "Memoria de intercambio (swap)",
            DiagStatus::Info,
            "No hay swap configurado",
        )
    } else {
        let pct = (swap_total - swap_free) as f64 / swap_total as f64 * 100.0;
        if pct > 80.0 {
            item(
                "swap",
                "Memoria de intercambio (swap)",
                DiagStatus::Warning,
                format!("Swap al {pct:.0} %: el sistema va justo de RAM"),
            )
        } else {
            item(
                "swap",
                "Memoria de intercambio (swap)",
                DiagStatus::Ok,
                format!("Swap al {pct:.0} % de {}", human(swap_total)),
            )
        }
    });

    // Reinicio pendiente
    out.push(if Path::new("/var/run/reboot-required").exists() {
        let pkgs = fs::read_to_string("/var/run/reboot-required.pkgs")
            .map(|c| c.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        item(
            "reboot",
            "Reinicio pendiente",
            DiagStatus::Warning,
            "Hay actualizaciones que no se aplican hasta reiniciar",
        )
        .details(pkgs)
    } else {
        item(
            "reboot",
            "Reinicio pendiente",
            DiagStatus::Ok,
            "No hace falta reiniciar",
        )
    });

    // Actualizaciones
    let (total, security) = fs::read_to_string("/var/lib/update-notifier/updates-available")
        .map(|c| parse_updates_available(&c))
        .unwrap_or((0, 0));
    out.push(match (total, security) {
        (0, _) => item(
            "updates",
            "Actualizaciones",
            DiagStatus::Ok,
            "El sistema está al día",
        ),
        (t, 0) => item(
            "updates",
            "Actualizaciones",
            DiagStatus::Info,
            format!("{t} actualizaciones disponibles"),
        )
        .action("system-update", "Actualizar"),
        (t, s) => item(
            "updates",
            "Actualizaciones",
            DiagStatus::Warning,
            format!("{s} de seguridad ({t} en total)"),
        )
        .action("system-update", "Actualizar"),
    });

    // Logs gigantes
    let big: Vec<String> = walkdir::WalkDir::new("/var/log")
        .max_depth(3)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file() && !e.path().starts_with("/var/log/journal"))
        .filter_map(|e| {
            e.metadata()
                .ok()
                .filter(|m| m.len() > 100 * 1024 * 1024)
                .map(|m| format!("{} ({})", e.path().display(), human(m.len())))
        })
        .collect();
    out.push(if big.is_empty() {
        item(
            "big-logs",
            "Logs de gran tamaño",
            DiagStatus::Ok,
            "Ningún log de /var/log supera 100 MB",
        )
    } else {
        item(
            "big-logs",
            "Logs de gran tamaño",
            DiagStatus::Warning,
            format!(
                "{} logs superan 100 MB (algo está escribiendo demasiado)",
                big.len()
            ),
        )
        .details(big)
    });

    // TRIM periódico en SSD
    let trim_enabled = Path::new("/etc/systemd/system/timers.target.wants/fstrim.timer").exists();
    out.push(if trim_enabled {
        item(
            "trim",
            "TRIM semanal de SSD",
            DiagStatus::Ok,
            "fstrim.timer está habilitado",
        )
    } else {
        item(
            "trim",
            "TRIM semanal de SSD",
            DiagStatus::Info,
            "fstrim.timer no está habilitado; puedes lanzar TRIM manualmente",
        )
        .action("fstrim", "Ejecutar TRIM")
    });
    out
}

/// ¿Está bloqueado el gestor de paquetes? Busca el inodo del lock en /proc/locks.
fn apt_lock_check() -> DiagnosticItem {
    let locks = fs::read_to_string("/proc/locks").unwrap_or_default();
    let held: Vec<String> = [
        "/var/lib/dpkg/lock-frontend",
        "/var/lib/dpkg/lock",
        "/var/lib/apt/lists/lock",
        "/var/cache/apt/archives/lock",
    ]
    .iter()
    .filter_map(|p| {
        let ino = fs::metadata(p).ok()?.ino();
        locks
            .lines()
            .find(|l| {
                l.split_whitespace()
                    .nth(5)
                    .is_some_and(|f| f.rsplit(':').next() == Some(&ino.to_string()))
            })
            .map(|l| {
                let pid = l.split_whitespace().nth(4).unwrap_or("?");
                let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
                    .map(|c| c.trim().to_owned())
                    .unwrap_or_default();
                format!("{p} bloqueado por {comm} (PID {pid})")
            })
    })
    .collect();
    if held.is_empty() {
        item(
            "apt-lock",
            "Gestor de paquetes",
            DiagStatus::Ok,
            "APT/dpkg libre",
        )
    } else {
        item(
            "apt-lock",
            "Gestor de paquetes",
            DiagStatus::Info,
            "APT/dpkg está en uso ahora mismo (p. ej. actualizaciones automáticas)",
        )
        .details(held)
    }
}

fn inode_usage(mount: &str) -> Option<f64> {
    let c = std::ffi::CString::new(mount).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: cadena C válida y búfer del tamaño correcto.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 || st.f_files == 0 {
        return None;
    }
    Some((st.f_files - st.f_ffree) as f64 / st.f_files as f64 * 100.0)
}

fn human(bytes: u64) -> String {
    let gb = bytes as f64 / 1024f64.powi(3);
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1024f64.powi(2))
    }
}
