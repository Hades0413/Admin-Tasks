use std::fs;

use super::{CAT_NETWORK, meta};
use crate::app::security::ports::{is_remote_access, is_sensitive, well_known};
use crate::app::security::{ScanContext, SecurityCheck};
use crate::domain::security::{Finding, ListeningSocket, Severity};

pub struct Firewall;

impl SecurityCheck for Firewall {
    meta!("firewall", CAT_NETWORK, "Cortafuegos (UFW)");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let f = self.finding();
        let Ok(conf) = fs::read_to_string("/etc/ufw/ufw.conf") else {
            return vec![
                f.fail(
                    Severity::High,
                    "UFW no está instalado; no se detecta ningún cortafuegos gestionado",
                )
                .commands([
                    "sudo apt install --no-install-recommends ufw",
                    "sudo ufw default deny incoming",
                    "sudo ufw enable",
                ]),
            ];
        };
        let enabled = conf
            .lines()
            .map(str::trim)
            .any(|l| l.eq_ignore_ascii_case("ENABLED=yes"));
        let service_active = ctx
            .system_unit("ufw.service")
            .is_some_and(|u| u.is_active());

        if enabled && service_active {
            return vec![f.pass("UFW está activo")];
        }
        let exposed = ctx
            .sockets
            .iter()
            .filter(|s| s.exposed && !ExposedPorts::is_benign(s))
            .count();
        let severity = if exposed > 0 {
            Severity::Critical
        } else {
            Severity::High
        };
        vec![f
            .fail(severity, format!("El cortafuegos está desactivado y hay {exposed} puertos escuchando en la red"))
            .remediation("Activa UFW denegando las conexiones entrantes por defecto. Si usas KDE Connect/GSConnect abre solo su rango.")
            .fix("enable-firewall", "Activar cortafuegos")
            .commands([
                "sudo ufw default deny incoming",
                "sudo ufw default allow outgoing",
                "sudo ufw enable",
            ])]
    }
}

pub struct ExposedPorts;

impl ExposedPorts {
    fn describe(s: &ListeningSocket) -> String {
        let owner = match (&s.container, &s.process, s.pid) {
            (Some(c), ..) => format!("contenedor {c}"),
            (None, Some(p), Some(pid)) => format!("{p} (PID {pid})"),
            _ => match socket_user(s.protocol, s.port) {
                Some(user) => match user_service(&user) {
                    Some(what) => format!("{what} (usuario «{user}»)"),
                    None => format!("proceso del usuario «{user}»"),
                },
                None => "proceso de otro usuario/root".into(),
            },
        };
        let service = well_known(s.port)
            .map(|w| format!(" · {w}"))
            .unwrap_or_default();
        format!(
            "{}/{} en {}{} → {}",
            s.port, s.protocol, s.address, service, owner
        )
    }

    /// Puertos UDP de infraestructura (DHCP, mDNS, SSDP) que es normal ver abiertos.
    pub(super) fn is_benign(s: &ListeningSocket) -> bool {
        s.protocol.starts_with("udp") && matches!(s.port, 67 | 68 | 546 | 547 | 1900 | 5353)
    }
}

impl SecurityCheck for ExposedPorts {
    meta!("exposed-ports", CAT_NETWORK, "Puertos abiertos a la red");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let exposed: Vec<&ListeningSocket> = ctx
            .sockets
            .iter()
            .filter(|s| s.exposed && !Self::is_benign(s))
            .collect();

        let sensitive: Vec<String> = exposed
            .iter()
            .filter(|s| is_sensitive(s.port))
            .map(|s| Self::describe(s))
            .collect();
        let remote: Vec<String> = exposed
            .iter()
            .filter(|s| is_remote_access(s.port))
            .map(|s| Self::describe(s))
            .collect();
        let other: Vec<String> = exposed
            .iter()
            .filter(|s| !is_sensitive(s.port) && !is_remote_access(s.port))
            .map(|s| Self::describe(s))
            .collect();

        let mut out = Vec::new();
        if !sensitive.is_empty() {
            out.push(
                self.finding()
                    .fail(Severity::Critical, format!("{} bases de datos/API escuchan en todas las interfaces", sensitive.len()))
                    .details(sensitive)
                    .remediation("Haz que escuchen solo en 127.0.0.1 (bind-address / listen_addresses) o, en Docker, publica el puerto como \"127.0.0.1:PUERTO:PUERTO\"."),
            );
        }
        if !remote.is_empty() {
            out.push(
                Finding::new("exposed-remote-ports", CAT_NETWORK, "Acceso remoto escuchando en la red")
                    .fail(Severity::High, format!("{} servicios de acceso remoto aceptan conexiones de la red", remote.len()))
                    .details(remote)
                    .remediation("Desactiva las herramientas que no uses o restringe el acceso con UFW / Tailscale."),
            );
        }
        if !other.is_empty() {
            let finding =
                Finding::new("exposed-other-ports", CAT_NETWORK, "Otros puertos abiertos");
            out.push(if ufw_blocks_incoming(ctx) {
                finding
                    .fail(Severity::Info, format!("{} puertos escuchan en la red, pero tu cortafuegos bloquea las conexiones entrantes", other.len()))
                    .details(other)
                    .remediation("No son accesibles desde fuera salvo que hayas añadido una regla de UFW que los permita. Solo hace falta actuar si no reconoces el servicio o no lo usas: en ese caso desactívalo (aparece al lado de cada puerto).")
            } else {
                finding
                    .fail(Severity::Low, format!("{} puertos adicionales escuchan en la red", other.len()))
                    .details(other)
                    .remediation("Sin cortafuegos activo, cualquier equipo de tu red puede conectarse a ellos. Activa UFW (ver «Cortafuegos») y desactiva los servicios que no reconozcas o no uses.")
            });
        }
        if out.is_empty() {
            out.push(
                self.finding()
                    .pass("Ningún servicio relevante escucha fuera de localhost"),
            );
        }
        out
    }
}

pub struct DockerExposure;

impl SecurityCheck for DockerExposure {
    meta!(
        "docker-exposure",
        CAT_NETWORK,
        "Contenedores Docker publicados"
    );

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let f = self.finding();
        let Some(containers) = &ctx.containers else {
            return vec![f.pass("Docker no está activo o no es accesible")];
        };
        let mut worst = None;
        let mut details = Vec::new();
        for c in containers.iter().filter(|c| c.state == "running") {
            for p in c.ports.iter().filter(|p| p.is_exposed()) {
                let host_port = p.host_port.unwrap_or_default();
                let sev = if is_sensitive(p.container_port) || is_sensitive(host_port) {
                    Severity::Critical
                } else {
                    Severity::High
                };
                worst = Some(worst.map_or(sev, |w: Severity| w.min(sev)));
                let label = well_known(p.container_port)
                    .map(|w| format!(" ({w})"))
                    .unwrap_or_default();
                details.push(format!(
                    "{}: 0.0.0.0:{} → {}/{}{}",
                    c.name, host_port, p.container_port, p.protocol, label
                ));
            }
        }
        match worst {
            None => vec![f.pass("Ningún contenedor en ejecución publica puertos en todas las interfaces")],
            Some(sev) => vec![f
                .fail(sev, format!("{} puertos de contenedores accesibles desde la red (Docker se salta UFW)", details.len()))
                .details(details)
                .remediation("En docker-compose usa \"127.0.0.1:5432:5432\" en lugar de \"5432:5432\" y vuelve a levantar con `docker compose up -d`.")],
        }
    }
}

/// UFW activo y con la política de entrada en DROP/REJECT (conexiones entrantes bloqueadas).
fn ufw_blocks_incoming(ctx: &ScanContext) -> bool {
    let enabled = fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|c| {
        c.lines()
            .any(|l| l.trim().eq_ignore_ascii_case("ENABLED=yes"))
    });
    let active = ctx
        .system_unit("ufw.service")
        .is_some_and(|u| u.is_active());
    let deny = fs::read_to_string("/etc/default/ufw").is_ok_and(|c| {
        c.lines().any(|l| {
            let l = l.trim();
            l.starts_with("DEFAULT_INPUT_POLICY=") && (l.contains("DROP") || l.contains("REJECT"))
        })
    });
    enabled && active && deny
}

/// Usuario dueño de un socket (de /proc/net/*): sirve cuando el proceso es de otro
/// usuario y no se puede ver su PID sin root.
fn socket_user(protocol: &str, port: u16) -> Option<String> {
    let file = match protocol {
        "tcp" | "tcp4" => "/proc/net/tcp",
        "tcp6" => "/proc/net/tcp6",
        "udp" | "udp4" => "/proc/net/udp",
        "udp6" => "/proc/net/udp6",
        _ => return None,
    };
    let want = format!(":{port:04X}");
    let uid = fs::read_to_string(file)
        .ok()?
        .lines()
        .skip(1)
        .find_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            (cols.get(1)?.ends_with(&want)).then(|| cols.get(7).map(|u| (*u).to_owned()))?
        })?;
    fs::read_to_string("/etc/passwd")
        .ok()?
        .lines()
        .find_map(|l| {
            let mut it = l.split(':');
            let (name, _, id) = (it.next()?, it.next()?, it.next()?);
            (id == uid).then(|| name.to_owned())
        })
}

/// Qué es el servicio de un usuario de sistema conocido.
fn user_service(user: &str) -> Option<&'static str> {
    Some(match user {
        "avahi" => "Avahi (mDNS: descubre impresoras y equipos de tu red)",
        "systemd-resolve" => "resolución de nombres DNS (systemd-resolved)",
        "systemd-timesync" => "hora de red (systemd-timesyncd)",
        "cups" | "lp" => "impresión (CUPS)",
        "colord" => "perfiles de color (colord)",
        "gdm" => "pantalla de inicio de sesión (GDM)",
        _ => return None,
    })
}
