//! Niveles de seguridad: conjuntos de arreglos que se aplican de una vez.

use serde::Serialize;

use crate::app::security::fixes;
use crate::app::settings::Settings;
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::infra::systemd::SystemdClient;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelItem {
    pub fix: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Lo que puede dejar de funcionar.
    pub impact: Option<&'static str>,
    pub needs_password: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityLevel {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub items: Vec<LevelItem>,
}

const fn item(
    fix: &'static str,
    title: &'static str,
    description: &'static str,
    impact: Option<&'static str>,
    needs_password: bool,
) -> LevelItem {
    LevelItem {
        fix,
        title,
        description,
        impact,
        needs_password,
    }
}

const BASIC: &[LevelItem] = &[
    item(
        "enable-firewall",
        "Cortafuegos activo",
        "UFW deniega conexiones entrantes (KDE Connect sigue funcionando).",
        Some("Servicios que esperas desde otros equipos de la red dejarán de ser accesibles"),
        true,
    ),
    item(
        "env-permissions",
        "Archivos .env privados",
        "Permisos 600 para que otros usuarios del sistema no lean tus secretos.",
        None,
        false,
    ),
    item(
        "ssh-permissions",
        "Permisos de ~/.ssh",
        "Carpeta 700 y claves privadas 600.",
        None,
        false,
    ),
    item(
        "sensitive-permissions",
        "Credenciales privadas",
        "~/.aws, ~/.docker, ~/.npmrc, ~/.pgpass… solo legibles por ti.",
        None,
        false,
    ),
];

const RECOMMENDED: &[LevelItem] = &[
    item(
        "kernel-hardening",
        "Kernel endurecido",
        "Ignora redirecciones ICMP, filtro anti-spoofing, oculta punteros del kernel…",
        None,
        true,
    ),
    item(
        "disable-unneeded",
        "Servicios innecesarios apagados",
        "cups-browsed, ModemManager, sssd, cloud-init y openvpn vacío.",
        Some("Si usas un módem 3G/4G o un dominio LDAP, no marques esto"),
        true,
    ),
    item(
        "remote-access-off",
        "Acceso remoto desactivado",
        "AnyDesk, TeamViewer, VirtualBox Web, xrdp y VNC dejan de arrancar.",
        Some("No podrás conectarte en remoto con ellos (usa Tailscale si lo necesitas)"),
        true,
    ),
];

const STRICT: &[LevelItem] = &[
    item(
        "mdns-off",
        "Descubrimiento en red desactivado",
        "Avahi (mDNS) y descubrimiento de impresoras.",
        Some("Dejarán de aparecer impresoras y equipos .local automáticamente"),
        true,
    ),
    item(
        "docker-group-off",
        "Salir del grupo docker",
        "El grupo docker equivale a root sin contraseña.",
        Some("Necesitarás «sudo docker» o Docker en modo rootless"),
        true,
    ),
];

pub fn levels() -> Vec<SecurityLevel> {
    let chain = |parts: &[&[LevelItem]]| {
        parts
            .iter()
            .flat_map(|p| p.iter().cloned())
            .collect::<Vec<_>>()
    };
    vec![
        SecurityLevel {
            id: "basic",
            name: "Básico",
            description: "Lo imprescindible, sin cambiar cómo trabajas.",
            items: chain(&[BASIC]),
        },
        SecurityLevel {
            id: "recommended",
            name: "Recomendado",
            description: "Para un equipo de desarrollo que sale de casa o se conecta a redes ajenas.",
            items: chain(&[BASIC, RECOMMENDED]),
        },
        SecurityLevel {
            id: "strict",
            name: "Estricto",
            description: "Máxima reducción de superficie de ataque. Puede requerir ajustar tu flujo de trabajo.",
            items: chain(&[BASIC, RECOMMENDED, STRICT]),
        },
    ]
}

/// Aplica los arreglos elegidos de un nivel (solo se aceptan los de ese nivel).
pub async fn apply<F>(
    level: &str,
    selected: &[String],
    settings: &Settings,
    systemd: &SystemdClient,
    mut on_report: F,
) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    let lvl = levels()
        .into_iter()
        .find(|l| l.id == level)
        .ok_or_else(|| AppError::NotFound(format!("nivel {level}")))?;
    let mut reports = Vec::new();
    for it in lvl
        .items
        .iter()
        .filter(|i| selected.iter().any(|s| s == i.fix))
    {
        let report = match fixes::apply(it.fix, settings, systemd).await {
            Ok(r) => r,
            Err(AppError::AuthRejected) => {
                return if reports.is_empty() {
                    Err(AppError::AuthRejected)
                } else {
                    Ok(reports)
                };
            }
            Err(e) => TaskReport {
                task: it.fix.into(),
                ok: false,
                message: format!("{}: {e}", it.title),
                freed_bytes: 0,
                kept_back: 0,
                output: String::new(),
            },
        };
        on_report(&report);
        reports.push(report);
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    #[test]
    fn levels_are_cumulative() {
        let l = super::levels();
        assert!(l[0].items.len() < l[1].items.len() && l[1].items.len() < l[2].items.len());
    }
}
