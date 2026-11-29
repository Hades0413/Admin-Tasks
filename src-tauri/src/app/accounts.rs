//! Cuentas de usuario y grupos con privilegios.

use std::collections::HashMap;
use std::fs;

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::privileged;

/// Grupos relevantes para la seguridad y qué permiten.
pub const GROUPS: &[(&str, &str, &str)] = &[
    (
        "sudo",
        "admin",
        "Administrador: puede ejecutar cualquier cosa como root con su contraseña",
    ),
    ("admin", "admin", "Administrador (nombre antiguo de sudo)"),
    (
        "docker",
        "root",
        "Equivale a root SIN contraseña (puede montar / en un contenedor)",
    ),
    ("lxd", "root", "Equivale a root (contenedores LXD)"),
    (
        "disk",
        "root",
        "Acceso directo a los discos: puede leer cualquier archivo",
    ),
    ("libvirt", "high", "Gestiona máquinas virtuales del sistema"),
    (
        "adm",
        "medium",
        "Lee los logs del sistema (pueden contener datos sensibles)",
    ),
    ("kvm", "low", "Usa la virtualización por hardware"),
    ("vboxusers", "low", "Usa dispositivos USB en VirtualBox"),
    ("lpadmin", "low", "Administra impresoras"),
    ("dialout", "low", "Usa puertos serie (Arduino, módems)"),
    ("plugdev", "low", "Monta dispositivos extraíbles"),
    ("sambashare", "low", "Comparte carpetas por la red"),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupInfo {
    pub name: String,
    pub risk: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub full_name: String,
    pub home: String,
    pub shell: String,
    pub can_login: bool,
    pub is_admin: bool,
    pub is_current: bool,
    pub groups: Vec<GroupInfo>,
    pub other_groups: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsReport {
    pub accounts: Vec<Account>,
    pub manageable_groups: Vec<GroupInfo>,
    pub uid0_accounts: Vec<String>,
    pub admin_count: usize,
}

fn group_info(name: &str) -> Option<GroupInfo> {
    GROUPS
        .iter()
        .find(|(g, ..)| *g == name)
        .map(|(g, risk, d)| GroupInfo {
            name: (*g).into(),
            risk,
            description: d,
        })
}

pub fn valid_username(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 32
        && u.chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && u.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

pub fn list() -> AppResult<AccountsReport> {
    let passwd = fs::read_to_string("/etc/passwd")?;
    let group = fs::read_to_string("/etc/group")?;
    let current = std::env::var("USER").unwrap_or_default();

    // grupo → miembros, y gid primario → nombre
    let mut members: HashMap<String, Vec<String>> = HashMap::new();
    for line in group.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() == 4 {
            members.insert(
                f[0].to_owned(),
                f[3].split(',')
                    .filter(|m| !m.is_empty())
                    .map(str::to_owned)
                    .collect(),
            );
        }
    }

    let mut uid0 = Vec::new();
    let mut accounts = Vec::new();
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() < 7 {
            continue;
        }
        let uid: u32 = f[2].parse().unwrap_or(0);
        if uid == 0 && f[0] != "root" {
            uid0.push(f[0].to_owned());
        }
        if !(1000..60000).contains(&uid) {
            continue;
        }
        let name = f[0].to_owned();
        let mut user_groups: Vec<String> = members
            .iter()
            .filter(|(_, m)| m.contains(&name))
            .map(|(g, _)| g.clone())
            .collect();
        user_groups.sort();
        let (known, other): (Vec<String>, Vec<String>) = user_groups
            .into_iter()
            .partition(|g| group_info(g).is_some());
        let groups: Vec<GroupInfo> = known.iter().filter_map(|g| group_info(g)).collect();
        accounts.push(Account {
            is_admin: groups.iter().any(|g| g.risk == "admin"),
            is_current: name == current,
            full_name: f[4].split(',').next().unwrap_or_default().to_owned(),
            home: f[5].to_owned(),
            can_login: !f[6].ends_with("nologin") && !f[6].ends_with("false"),
            shell: f[6].to_owned(),
            uid,
            name,
            groups,
            other_groups: other,
        });
    }
    let admin_count = accounts
        .iter()
        .filter(|a| a.is_admin && a.can_login)
        .count();
    Ok(AccountsReport {
        accounts,
        manageable_groups: GROUPS
            .iter()
            .filter(|(g, ..)| *g != "admin")
            .filter_map(|(g, ..)| group_info(g))
            .collect(),
        uid0_accounts: uid0,
        admin_count,
    })
}

/// Acciones sobre cuentas, con salvaguardas contra quedarse sin acceso.
pub async fn perform(action: &str, user: &str, group: Option<&str>) -> AppResult<TaskReport> {
    if !valid_username(user) {
        return Err(AppError::InvalidInput("nombre de usuario no válido".into()));
    }
    let report = list()?;
    let account = report
        .accounts
        .iter()
        .find(|a| a.name == user)
        .ok_or_else(|| AppError::NotFound(format!("usuario {user}")))?;
    let task = match (action, group) {
        ("group-add", Some(g)) | ("group-remove", Some(g)) => {
            if group_info(g).is_none() || g == "admin" {
                return Err(AppError::InvalidInput(format!("grupo no gestionable: {g}")));
            }
            if action == "group-remove"
                && g == "sudo"
                && account.is_admin
                && report.admin_count <= 1
            {
                return Err(AppError::InvalidInput("es el único administrador: si le quitas sudo nadie podrá administrar el equipo".into()));
            }
            format!("{action}:{user}:{g}")
        }
        ("lock", None) => {
            if account.is_current {
                return Err(AppError::InvalidInput(
                    "no puedes bloquear tu propia cuenta".into(),
                ));
            }
            if account.is_admin && report.admin_count <= 1 {
                return Err(AppError::InvalidInput("es el único administrador".into()));
            }
            format!("user-lock:{user}")
        }
        ("unlock", None) => format!("user-unlock:{user}"),
        _ => {
            return Err(AppError::InvalidInput(format!(
                "acción no válida: {action}"
            )));
        }
    };
    let mut r = privileged::run_root_tasks(&[task], |_| {}).await?;
    r.pop()
        .ok_or_else(|| AppError::Internal("sin resultado".into()))
}

#[cfg(test)]
mod tests {
    use super::valid_username;

    #[test]
    fn usernames() {
        assert!(valid_username("hades"));
        assert!(valid_username("dev_user-2"));
        for bad in ["", "Root", "a:b", "x;id", "../x", "-rf", &"a".repeat(33)] {
            assert!(!valid_username(bad), "{bad}");
        }
    }
}
