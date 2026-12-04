use std::fs;
use std::path::Path;

use super::{CAT_SERVICES, meta};
use crate::app::security::{ScanContext, SecurityCheck};
use crate::domain::security::{Finding, Severity};
use crate::domain::service::UnitStatus;

fn state_label(u: &UnitStatus) -> String {
    let run = if u.is_active() {
        "en ejecución"
    } else {
        "parado"
    };
    let boot = if u.is_enabled() {
        "arranca con el sistema"
    } else {
        "no arranca solo"
    };
    format!("{run}, {boot}")
}

// ── Acceso remoto ───────────────────────────────────────────────

pub struct RemoteAccess;

const REMOTE_TOOLS: [(&str, &str); 9] = [
    ("anydesk.service", "AnyDesk"),
    ("teamviewerd.service", "TeamViewer"),
    ("rustdesk.service", "RustDesk"),
    ("vboxweb-service.service", "VirtualBox Web Service"),
    ("xrdp.service", "xrdp (RDP)"),
    ("x11vnc.service", "x11vnc"),
    ("vncserver@:1.service", "VNC"),
    ("ssh.service", "OpenSSH"),
    ("chrome-remote-desktop.service", "Chrome Remote Desktop"),
];

impl SecurityCheck for RemoteAccess {
    meta!(
        "remote-access",
        CAT_SERVICES,
        "Herramientas de acceso remoto"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let mut details: Vec<String> = REMOTE_TOOLS
            .iter()
            .filter_map(|(unit, label)| {
                let u = ctx.system_unit(unit)?;
                (u.is_active() || u.is_enabled()).then(|| format!("{label}: {}", state_label(u)))
            })
            .collect();
        if let Some(u) = ctx
            .user_units
            .get("code-tunnel.service")
            .filter(|u| u.is_active() || u.is_enabled())
        {
            details.push(format!("VS Code Tunnel: {}", state_label(u)));
        }

        match details.len() {
            0 => vec![self.finding().pass("No hay herramientas de acceso remoto activas")],
            n => vec![self
                .finding()
                .fail(
                    if n > 1 { Severity::High } else { Severity::Medium },
                    format!("{n} vías de acceso remoto activas o habilitadas al arranque"),
                )
                .details(details)
                .remediation("Cada herramienta es una puerta más. Quédate con una (Tailscale es la más segura) y deshabilita el resto desde «Servicios de desarrollo».")],
        }
    }
}

// ── Servidor SSH ────────────────────────────────────────────────

pub struct SshServer;

/// Directivas efectivas de sshd: la primera aparición gana, como en OpenSSH.
fn sshd_directive(configs: &[String], key: &str) -> Option<String> {
    configs.iter().flat_map(|c| c.lines()).find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') || line.to_lowercase().starts_with("match ") {
            return None;
        }
        let mut parts = line.split_whitespace();
        let k = parts.next()?;
        k.eq_ignore_ascii_case(key)
            .then(|| parts.next().unwrap_or_default().to_lowercase())
    })
}

impl SecurityCheck for SshServer {
    meta!("ssh-server", CAT_SERVICES, "Configuración del servidor SSH");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let unit = ctx
            .system_unit("ssh.service")
            .or_else(|| ctx.system_unit("sshd.service"));
        let Some(unit) = unit.filter(|u| u.is_active() || u.is_enabled()) else {
            return vec![self.finding().pass("El servidor SSH no está activo")];
        };

        // Los archivos de sshd_config.d se leen antes que el principal (Include al inicio).
        let mut configs = Vec::new();
        if let Ok(dir) = fs::read_dir("/etc/ssh/sshd_config.d") {
            let mut files: Vec<_> = dir
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "conf"))
                .collect();
            files.sort();
            configs.extend(files.iter().filter_map(|p| fs::read_to_string(p).ok()));
        }
        if let Ok(main) = fs::read_to_string("/etc/ssh/sshd_config") {
            configs.push(main);
        }
        if configs.is_empty() {
            return vec![self.finding().error("No se pudo leer /etc/ssh/sshd_config")];
        }

        let mut issues = Vec::new();
        let password =
            sshd_directive(&configs, "PasswordAuthentication").unwrap_or_else(|| "yes".into());
        if password == "yes" {
            issues.push("PasswordAuthentication yes: admite ataques de fuerza bruta".to_owned());
        }
        if let Some(root) = sshd_directive(&configs, "PermitRootLogin")
            && root == "yes"
        {
            issues.push("PermitRootLogin yes: root puede entrar con contraseña".to_owned());
        }
        if sshd_directive(&configs, "PermitEmptyPasswords").as_deref() == Some("yes") {
            issues.push("PermitEmptyPasswords yes".to_owned());
        }

        if issues.is_empty() {
            return vec![
                self.finding()
                    .pass(format!("SSH {} y solo con claves", state_label(unit))),
            ];
        }
        // Quitar las contraseñas sin una clave autorizada deja fuera a quien entra por SSH
        let has_keys =
            std::fs::read_to_string(ctx.home.join(".ssh/authorized_keys")).is_ok_and(|c| {
                c.lines()
                    .any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            });
        let remediation = if has_keys {
            "Ya entras con clave (tienes ~/.ssh/authorized_keys), así que puedes desactivar las contraseñas: \
             crea /etc/ssh/sshd_config.d/10-hardening.conf con «PasswordAuthentication no» y «PermitRootLogin no». \
             Si no usas este equipo como servidor SSH, es más sencillo desactivarlo."
        } else {
            "No tienes ninguna clave autorizada (~/.ssh/authorized_keys): si desactivas las contraseñas no podrás \
             entrar por SSH. Si no usas este equipo como servidor SSH, desactívalo. Si lo usas, primero copia tu clave \
             desde el equipo con el que entras (ssh-copy-id usuario@este-equipo) y después aplica el endurecimiento."
        };
        let mut commands = vec!["sudo systemctl disable --now ssh".to_owned()];
        if has_keys {
            commands.push("printf 'PasswordAuthentication no\\nPermitRootLogin no\\n' | sudo tee /etc/ssh/sshd_config.d/10-hardening.conf".into());
            commands.push("sudo systemctl reload ssh".into());
        }
        vec![
            self.finding()
                .fail(Severity::High, "SSH está activo con opciones inseguras")
                .details(issues)
                .remediation(remediation)
                .commands(commands),
        ]
    }
}

// ── Servicios prescindibles ─────────────────────────────────────

/// Servicios que en un equipo de escritorio de desarrollo suelen sobrar, con el motivo.
pub(crate) fn unneeded_candidates() -> Vec<(&'static str, &'static str)> {
    let mut candidates: Vec<(&'static str, &'static str)> = vec![
        (
            "cups-browsed.service",
            "busca impresoras en red; tuvo un RCE en 2024",
        ),
        ("ModemManager.service", "solo útil con módems 3G/4G"),
        ("whoopsie.service", "envía informes de errores"),
        (
            "postfix.service",
            "servidor de correo instalado como dependencia (rkhunter, smartmontools…); innecesario en un escritorio",
        ),
    ];
    if !Path::new("/etc/sssd/sssd.conf").exists() {
        candidates.push((
            "sssd.service",
            "pensado para dominios LDAP/AD y no está configurado",
        ));
    }
    if !Path::new("/etc/cloud/cloud-init.disabled").exists()
        && !Path::new("/var/lib/cloud/instance").exists()
    {
        candidates.push(("cloud-init.service", "pensado para máquinas en la nube"));
    }
    let openvpn_empty = ["/etc/openvpn/client", "/etc/openvpn/server"]
        .iter()
        .all(|d| {
            fs::read_dir(d)
                .map(|mut r| r.next().is_none())
                .unwrap_or(true)
        });
    if openvpn_empty {
        candidates.push(("openvpn.service", "no hay ninguna configuración de OpenVPN"));
    }

    candidates
}

pub struct UnneededServices;

impl SecurityCheck for UnneededServices {
    meta!(
        "unneeded-services",
        CAT_SERVICES,
        "Servicios que probablemente sobran"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let candidates = unneeded_candidates();
        let mut details = Vec::new();
        let mut units = Vec::new();
        for (unit, why) in candidates {
            if let Some(u) = ctx
                .system_unit(unit)
                .filter(|u| u.is_active() || u.is_enabled())
            {
                details.push(format!("{unit}: {why} ({})", state_label(u)));
                units.push(unit);
            }
        }
        if let Some(u) = ctx
            .user_units
            .get("rygel.service")
            .filter(|u| u.is_active())
        {
            details.push(format!(
                "rygel (usuario): comparte tus archivos multimedia por DLNA ({})",
                state_label(u)
            ));
        }

        if details.is_empty() {
            return vec![
                self.finding()
                    .pass("No se detectan servicios innecesarios activos"),
            ];
        }
        let mut commands = Vec::new();
        if !units.is_empty() {
            commands.push(format!("sudo systemctl disable --now {}", units.join(" ")));
        }
        vec![self
            .finding()
            .fail(Severity::Low, format!("{} servicios activos que no parecen necesarios", details.len()))
            .details(details)
            .remediation("Menos servicios = menos superficie de ataque y menos RAM. Puedes desactivarlos desde «Servicios del sistema».")
            .commands(commands)
            .fix("disable-unneeded", "Desactivar estos servicios")]
    }
}

#[cfg(test)]
mod tests {
    use super::sshd_directive;

    #[test]
    fn sshd_first_match_wins() {
        let configs = vec![
            "# comentario\nPasswordAuthentication no\n".to_owned(),
            "PasswordAuthentication yes\nPermitRootLogin prohibit-password\nMatch User x\n"
                .to_owned(),
        ];
        assert_eq!(
            sshd_directive(&configs, "passwordauthentication").as_deref(),
            Some("no")
        );
        assert_eq!(
            sshd_directive(&configs, "PermitRootLogin").as_deref(),
            Some("prohibit-password")
        );
        assert_eq!(sshd_directive(&configs, "PermitEmptyPasswords"), None);
    }
}
