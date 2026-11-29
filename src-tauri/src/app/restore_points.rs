//! Puntos de restauración con Timeshift.
//!
//! Admin Tasks no configura Timeshift: el disco y el tipo (RSYNC) los elige el
//! usuario en la propia app de Timeshift. Aquí solo se lee su estado, se listan
//! y crean puntos (mediante el helper) y se borran los que el usuario elija.
//! Restaurar se hace siempre desde Timeshift, que reinicia de forma segura.

use std::path::Path;

use serde::Serialize;
use serde_json::Value;

const BIN: &str = "/usr/bin/timeshift";
const CONFIG: &str = "/etc/timeshift/timeshift.json";

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TimeshiftStatus {
    pub installed: bool,
    /// Tiene disco de copias elegido (configuración guardada).
    pub configured: bool,
    /// "rsync", "btrfs" o vacío si no se pudo leer.
    pub mode: String,
    /// Programaciones activas (mensual, semanal, diaria…).
    pub schedules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub name: String,
    pub tags: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotList {
    pub device: String,
    pub free: String,
    pub snapshots: Vec<Snapshot>,
}

pub fn status() -> TimeshiftStatus {
    let installed = Path::new(BIN).exists();
    let mut st = TimeshiftStatus {
        installed,
        ..Default::default()
    };
    if !installed || !Path::new(CONFIG).exists() {
        return st;
    }
    let Ok(text) = std::fs::read_to_string(CONFIG) else {
        // Existe pero no es legible: está configurado, sin más detalle.
        st.configured = true;
        return st;
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return st;
    };
    let field = |k: &str| json.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    st.configured = !field("backup_device_uuid").is_empty();
    st.mode = if field("btrfs_mode") == "true" {
        "btrfs"
    } else {
        "rsync"
    }
    .into();
    for (key, label) in [
        ("schedule_boot", "al arrancar"),
        ("schedule_hourly", "cada hora"),
        ("schedule_daily", "diaria"),
        ("schedule_weekly", "semanal"),
        ("schedule_monthly", "mensual"),
    ] {
        if field(key) == "true" {
            st.schedules.push(label.into());
        }
    }
    st
}

fn is_tags(t: &str) -> bool {
    !t.is_empty() && t.len() <= 6 && t.chars().all(|c| "OBHDWM".contains(c))
}

/// Interpreta `timeshift --list --scripted`.
pub fn parse_list(out: &str) -> SnapshotList {
    let mut list = SnapshotList::default();
    let mut in_table = false;
    for line in out.lines() {
        let l = line.trim();
        if let Some(v) = l
            .strip_prefix("Device")
            .and_then(|r| r.trim_start().strip_prefix(':'))
        {
            list.device = v.trim().to_owned();
        } else if l.contains("snapshots,") && l.ends_with("free") {
            list.free = l
                .split(',')
                .nth(1)
                .unwrap_or("")
                .trim()
                .trim_end_matches(" free")
                .to_owned();
        } else if l.starts_with("---") {
            in_table = true;
        } else if in_table && !l.is_empty() {
            let mut tok = l.split_whitespace().peekable();
            let _num = tok.next();
            if tok.peek() == Some(&">") {
                tok.next();
            }
            let Some(name) = tok.next() else { continue };
            if name.len() != 19 || !name.as_bytes()[0].is_ascii_digit() {
                continue;
            }
            let rest: Vec<&str> = tok.collect();
            let (tags, desc) = match rest.first() {
                Some(t) if is_tags(t) => (t.to_string(), rest[1..].join(" ")),
                _ => (String::new(), rest.join(" ")),
            };
            list.snapshots.push(Snapshot {
                name: name.to_owned(),
                tags,
                description: desc,
            });
        }
    }
    // Más recientes primero
    list.snapshots.reverse();
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timeshift_list() {
        let out = "Mounted '/dev/sdb1' at '/run/timeshift/1/backup'\nDevice : /dev/sdb1\nUUID   : 1234\nPath   : /run/timeshift/1/backup\nMode   : RSYNC\nStatus : OK\n2 snapshots, 812.3 GB free\n\nNum     Name                 Tags  Description\n------------------------------------------------------------------------------\n0    >  2026-11-27_00-00-01  D\n1    >  2026-11-28_18-30-01  O     Admin Tasks antes de actualizar\n";
        let l = parse_list(out);
        assert_eq!(l.device, "/dev/sdb1");
        assert_eq!(l.free, "812.3 GB");
        assert_eq!(l.snapshots.len(), 2);
        assert_eq!(l.snapshots[0].name, "2026-11-28_18-30-01");
        assert_eq!(l.snapshots[0].tags, "O");
        assert_eq!(
            l.snapshots[0].description,
            "Admin Tasks antes de actualizar"
        );
        assert_eq!(l.snapshots[1].tags, "D");
        assert_eq!(l.snapshots[1].description, "");
    }

    #[test]
    fn empty_list() {
        assert!(parse_list("No snapshots found").snapshots.is_empty());
    }
}
