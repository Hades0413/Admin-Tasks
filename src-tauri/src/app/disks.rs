//! Discos y particiones (como la app «Discos»): qué hay, dónde está montado,
//! cuánto ocupa, montar/desmontar (udisks, con polkit) y montar al iniciar
//! (/etc/fstab, mediante la tarea cerrada del helper). Sin formatear ni
//! particionar: eso es destructivo y se deja a GNOME Discos.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::app::toolchains::run_program;
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Partition {
    pub name: String,
    pub path: String,
    pub fstype: Option<String>,
    pub label: Option<String>,
    pub uuid: Option<String>,
    pub size: u64,
    pub used: Option<u64>,
    pub available: Option<u64>,
    pub mountpoint: Option<String>,
    /// Del sistema (/, /boot, swap, cifrada, LVM): no se ofrecen acciones.
    pub system: bool,
    /// Está en /etc/fstab.
    pub in_fstab: bool,
    /// La entrada de fstab la creó Admin Tasks (se puede quitar desde aquí).
    pub fstab_managed: bool,
    /// Sin sistema de archivos detectado por udev aunque puede tenerlo (p. ej.
    /// sectores ilegibles donde se buscan las firmas): se puede identificar como root.
    pub undetected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub name: String,
    pub path: String,
    pub model: Option<String>,
    pub size: u64,
    /// nvme, sata, usb…
    pub transport: Option<String>,
    pub rotational: bool,
    pub removable: bool,
    pub partitions: Vec<Partition>,
    /// Errores de lectura/escritura del kernel en este arranque.
    pub io_errors: u32,
    /// Velocidad del enlace USB (480 = USB 2.0, 5000 = USB 3.0…). `None` si no es USB.
    pub usb_speed_mbps: Option<u32>,
}

const SYSTEM_MOUNTS: &[&str] = &["/", "/boot", "/boot/efi", "/home", "/usr", "/var", "[SWAP]"];

fn str_field(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn num_field(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(|x| {
        x.as_u64()
            .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
    })
}

fn flag(v: &Value, k: &str) -> bool {
    v.get(k).is_some_and(|x| {
        x.as_bool().unwrap_or(false) || x.as_str() == Some("1") || x.as_u64() == Some(1)
    })
}

/// Entradas de /etc/fstab: `UUID=…` (clave = UUID) o rutas de dispositivo
/// (clave = ruta real, p. ej. `/dev/sda1` para `/dev/disk/by-id/…`).
fn fstab_entries() -> Vec<(String, bool)> {
    fs::read_to_string("/etc/fstab")
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let first = l.split_whitespace().next()?;
            let key = match first.strip_prefix("UUID=") {
                Some(u) => u.to_owned(),
                None if first.starts_with("/dev/") => {
                    fs::canonicalize(first).ok()?.to_string_lossy().into_owned()
                }
                None => return None,
            };
            Some((key, l.contains("# admin-tasks")))
        })
        .collect()
}

/// Eventos de salud de discos en este arranque (registro del sistema).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HealthEvents {
    /// Bloques que Btrfs reparó solo (con la copia DUP o del otro disco).
    pub btrfs_repaired: u32,
    /// Bloques dañados que Btrfs no pudo reparar (archivo afectado).
    pub btrfs_unrepaired: u32,
    /// Avisos de smartd (sectores pendientes nuevos, pruebas fallidas…).
    pub smart_warnings: Vec<String>,
}

fn journal_lines(args: &[&str]) -> String {
    Command::new("/usr/bin/journalctl")
        .args(["-b", "-o", "cat", "--no-pager"])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Interpreta los mensajes del kernel (Btrfs) y de smartd.
pub fn parse_health(kernel: &str, smartd: &str) -> HealthEvents {
    let mut ev = HealthEvents::default();
    for l in kernel.lines().filter(|l| l.contains("BTRFS")) {
        if l.contains("read error corrected") || l.contains("fixed up error") {
            ev.btrfs_repaired += 1;
        } else if l.contains("unable to fixup") {
            ev.btrfs_unrepaired += 1;
        }
    }
    ev.smart_warnings = smartd
        .lines()
        .filter(|l| {
            [
                "Currently unreadable",
                "Offline uncorrectable",
                "error count increased",
                "FAILED",
                "Failed",
            ]
            .iter()
            .any(|k| l.contains(k))
        })
        .map(|l| l.trim().to_owned())
        .collect();
    ev
}

pub fn health_events() -> HealthEvents {
    let kernel = journal_lines(&[
        "-k",
        "-g",
        "BTRFS.*(read error corrected|fixed up error|unable to fixup)",
    ]);
    let smartd = journal_lines(&[
        "-u",
        "smartmontools.service",
        "-g",
        "unreadable|uncorrectable|error count increased|FAILED|Failed",
    ]);
    parse_health(&kernel, &smartd)
}

/// Errores de E/S del kernel por disco en este arranque (caché de 60 s).
pub fn io_errors() -> std::collections::HashMap<String, u32> {
    use std::sync::Mutex;
    use std::time::Instant;
    type Cache = Option<(Instant, std::collections::HashMap<String, u32>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    if let Ok(c) = CACHE.lock()
        && let Some((t, m)) = c.as_ref()
        && t.elapsed().as_secs() < 60
    {
        return m.clone();
    }
    let out = Command::new("/usr/bin/journalctl")
        .args([
            "-k",
            "-b",
            "-o",
            "cat",
            "--no-pager",
            "-g",
            "I/O error, dev ",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let mut m = std::collections::HashMap::new();
    for l in out.lines() {
        if let Some(rest) = l.split("I/O error, dev ").nth(1) {
            let dev = rest.split([',', ' ']).next().unwrap_or("");
            if !dev.is_empty() {
                *m.entry(dev.to_owned()).or_insert(0) += 1;
            }
        }
    }
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((Instant::now(), m.clone()));
    }
    m
}

fn partition(p: &Value, fstab: &[(String, bool)]) -> Partition {
    let mountpoint = p
        .get("mountpoints")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find_map(|m| m.as_str().map(str::to_owned)));
    let fstype = str_field(p, "fstype");
    let uuid = str_field(p, "uuid");
    let system = mountpoint
        .as_deref()
        .is_some_and(|m| SYSTEM_MOUNTS.contains(&m))
        || matches!(
            fstype.as_deref(),
            Some("crypto_LUKS" | "LVM2_member" | "swap")
        )
        || p.get("children")
            .is_some_and(|c| c.as_array().is_some_and(|a| !a.is_empty()));
    let path = str_field(p, "path").unwrap_or_default();
    let entry = uuid
        .as_ref()
        .and_then(|u| fstab.iter().find(|(x, _)| x == u))
        .or_else(|| fstab.iter().find(|(x, _)| *x == path));
    let has_children = p
        .get("children")
        .is_some_and(|c| c.as_array().is_some_and(|a| !a.is_empty()));
    Partition {
        name: str_field(p, "name").unwrap_or_default(),
        undetected: fstype.is_none() && !system && !has_children && p["type"] == "part",
        path,
        label: str_field(p, "label"),
        size: num_field(p, "size").unwrap_or(0),
        used: num_field(p, "fsused"),
        available: num_field(p, "fsavail"),
        system,
        in_fstab: entry.is_some(),
        fstab_managed: entry.is_some_and(|(_, managed)| *managed),
        fstype,
        uuid,
        mountpoint,
    }
}

pub fn list() -> AppResult<Vec<Disk>> {
    let out = Command::new("/usr/bin/lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,PATH,TYPE,SIZE,FSTYPE,LABEL,UUID,MOUNTPOINTS,MODEL,ROTA,RM,TRAN,FSAVAIL,FSUSED",
        ])
        .stdin(Stdio::null())
        .output()?;
    let json: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| AppError::Internal(format!("lsblk: {e}")))?;
    let fstab = fstab_entries();
    let errors = io_errors();
    Ok(json["blockdevices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| {
            d["type"] == "disk" && !str_field(d, "name").unwrap_or_default().starts_with("zram")
        })
        .map(|d| {
            let children = d
                .get("children")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            // Disco sin particiones con sistema de archivos directo (p. ej. USB formateado entero)
            let partitions = if children.is_empty() && str_field(d, "fstype").is_some() {
                vec![partition(d, &fstab)]
            } else {
                children.iter().map(|p| partition(p, &fstab)).collect()
            };
            Disk {
                name: str_field(d, "name").unwrap_or_default(),
                path: str_field(d, "path").unwrap_or_default(),
                model: str_field(d, "model").map(|m| m.trim().to_owned()),
                size: num_field(d, "size").unwrap_or(0),
                transport: str_field(d, "tran"),
                rotational: flag(d, "rota"),
                removable: flag(d, "rm"),
                io_errors: errors
                    .get(&str_field(d, "name").unwrap_or_default())
                    .copied()
                    .unwrap_or(0),
                usb_speed_mbps: usb_speed(&str_field(d, "name").unwrap_or_default()),
                partitions,
            }
        })
        .collect())
}

/// Velocidad negociada del dispositivo USB que contiene el disco: se sube desde
/// /sys/block/<disco>/device hasta el primer directorio con `speed` (en Mbit/s).
fn usb_speed(name: &str) -> Option<u32> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let dev = std::fs::canonicalize(format!("/sys/block/{name}/device")).ok()?;
    dev.ancestors()
        .take_while(|p| p.starts_with("/sys/devices"))
        .find(|p| p.join("idVendor").is_file())
        .and_then(|p| std::fs::read_to_string(p.join("speed")).ok())
        .and_then(|s| s.trim().parse::<f32>().ok())
        .map(|v| v as u32)
}

/// La partición debe existir y no ser del sistema.
fn find_partition(path: &str) -> AppResult<Partition> {
    let p = list()?
        .into_iter()
        .flat_map(|d| d.partitions)
        .find(|p| p.path == path)
        .ok_or_else(|| AppError::NotFound(format!("partición {path}")))?;
    if p.system {
        return Err(AppError::InvalidInput(
            "es una partición del sistema: no se toca desde aquí".into(),
        ));
    }
    Ok(p)
}

/// La partición debe existir, no ser del sistema y tener sistema de archivos.
fn checked_partition(path: &str) -> AppResult<Partition> {
    let p = list()?
        .into_iter()
        .flat_map(|d| d.partitions)
        .find(|p| p.path == path)
        .ok_or_else(|| AppError::NotFound(format!("partición {path}")))?;
    if p.system {
        return Err(AppError::InvalidInput(
            "es una partición del sistema: no se toca desde aquí".into(),
        ));
    }
    if p.fstype.is_none() {
        return Err(AppError::InvalidInput(
            "la partición no tiene sistema de archivos".into(),
        ));
    }
    Ok(p)
}

/// Montar o desmontar con udisks (pide permiso con polkit si hace falta).
pub async fn mount(path: &str, mount: bool) -> AppResult<TaskReport> {
    let p = checked_partition(path)?;
    let verb = if mount { "mount" } else { "unmount" };
    let out = run_program(
        Path::new("/usr/bin/udisksctl"),
        &[verb, "-b", &p.path],
        Duration::from_secs(60),
    )
    .await?;
    let name = p.label.clone().unwrap_or_else(|| p.name.clone());
    Ok(TaskReport {
        task: format!("disk:{verb}"),
        ok: out.success,
        message: if out.success {
            if mount {
                format!("{name} montada")
            } else {
                format!("{name} desmontada")
            }
        } else if out.output.contains("target is busy") || out.output.contains("busy") {
            format!("{name} está en uso: cierra las apps que la usan")
        } else {
            format!(
                "No se pudo {} {name}",
                if mount { "montar" } else { "desmontar" }
            )
        },
        freed_bytes: 0,
        kept_back: 0,
        output: out.output,
    })
}

/// Tarea del helper para cambiar el nombre de una partición de datos.
pub fn rename_task(path: &str, label: &str) -> AppResult<String> {
    let p = find_partition(path)?;
    let label = label.trim();
    let valid = (1..=16).contains(&label.len())
        && !label.starts_with('-')
        && label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(AppError::InvalidInput(
            "usa de 1 a 16 letras, números, guiones o guiones bajos (sin espacios)".into(),
        ));
    }
    Ok(format!("disk-label:{}:{label}", p.name))
}

/// Id de la tarea del helper para (des)activar el montaje al iniciar.
pub fn automount_task(path: &str, enabled: bool) -> AppResult<String> {
    let p = find_partition(path)?;
    // Sin UUID visible (udev no detectó el sistema de archivos): el helper lo
    // identifica como root y usa la ruta por número de serie.
    if p.uuid.is_none() && (p.undetected || p.fstab_managed) {
        if !enabled && !p.fstab_managed {
            return Err(AppError::InvalidInput(
                "esa entrada de /etc/fstab no la creó Admin Tasks: edítala a mano".into(),
            ));
        }
        if enabled && p.in_fstab {
            return Err(AppError::InvalidInput("ya está en /etc/fstab".into()));
        }
        return Ok(format!(
            "{}:{}",
            if enabled {
                "fstab-add-dev"
            } else {
                "fstab-remove-dev"
            },
            p.name
        ));
    }
    let p = checked_partition(path)?;
    let uuid = p
        .uuid
        .ok_or_else(|| AppError::InvalidInput("la partición no tiene UUID".into()))?;
    if !enabled && !p.fstab_managed {
        return Err(AppError::InvalidInput(
            "esa entrada de /etc/fstab no la creó Admin Tasks: edítala a mano".into(),
        ));
    }
    if enabled && p.in_fstab {
        return Err(AppError::InvalidInput("ya está en /etc/fstab".into()));
    }
    Ok(format!(
        "{}:{uuid}",
        if enabled { "fstab-add" } else { "fstab-remove" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_partitions() {
        let fstab = vec![
            ("aaaa-1111".to_string(), true),
            ("bbbb-2222".to_string(), false),
        ];
        let root = partition(
            &json!({"name":"nvme0n1p2","path":"/dev/nvme0n1p2","fstype":"ext4","uuid":"x","size":1,"mountpoints":["/boot"]}),
            &fstab,
        );
        assert!(root.system);
        let luks = partition(
            &json!({"name":"nvme0n1p3","path":"/dev/nvme0n1p3","fstype":"crypto_LUKS","size":1,"mountpoints":[null]}),
            &fstab,
        );
        assert!(luks.system);
        let data = partition(
            &json!({"name":"sdb1","path":"/dev/sdb1","fstype":"ext4","label":"Datos","uuid":"aaaa-1111","size":"500","fsavail":"100","fsused":"400","mountpoints":["/media/user/Datos"]}),
            &fstab,
        );
        assert!(!data.system && data.in_fstab && data.fstab_managed);
        assert_eq!((data.size, data.used), (500, Some(400)));
        let manual = partition(
            &json!({"name":"sda1","path":"/dev/sda1","fstype":"ext4","uuid":"bbbb-2222","size":1,"mountpoints":[null]}),
            &fstab,
        );
        assert!(manual.in_fstab && !manual.fstab_managed && manual.mountpoint.is_none());
    }

    #[test]
    fn parses_health_events() {
        let k = "BTRFS info (device sda1): read error corrected: ino 257 off 0 (dev /dev/sda1 sector 9)\nBTRFS info (device sda1): fixed up error at logical 1 on dev /dev/sda1\nBTRFS error (device sda1): unable to fixup (regular) error at logical 2 on dev /dev/sda1\n";
        let s = "Device: /dev/sda [SAT], 2 Currently unreadable (pending) sectors\nDevice: /dev/sda [SAT], SMART Usage Attribute: 194 Temperature_Celsius changed from 41 to 42\n";
        let ev = parse_health(k, s);
        assert_eq!((ev.btrfs_repaired, ev.btrfs_unrepaired), (2, 1));
        assert_eq!(ev.smart_warnings.len(), 1);
    }

    #[test]
    #[ignore = "lee los discos reales: cargo test -- --ignored --nocapture"]
    fn lists_this_machine() {
        for d in list().unwrap() {
            println!(
                "{} {:?} {:?} rota={}",
                d.path, d.model, d.transport, d.rotational
            );
            for p in d.partitions {
                println!(
                    "   {} {:?} {:?} montada={:?} sistema={} fstab={}",
                    p.path, p.fstype, p.label, p.mountpoint, p.system, p.in_fstab
                );
            }
        }
    }
}
