//! Sockets en escucha enriquecidos con su proceso o contenedor.

use crate::domain::container::ContainerInfo;
use crate::domain::security::{Connection, ListeningSocket};
use crate::infra::procfs;

/// Dueños de los sockets (recorre los archivos abiertos de todos los procesos,
/// lo más caro): puertos, conexiones y el resto de consumidores comparten el
/// resultado durante 5 s (al cambiar de subpestaña en Red no se repite).
fn owners() -> std::collections::HashMap<u64, (u32, String)> {
    static CACHE: crate::util::Cached<std::collections::HashMap<u64, (u32, String)>> =
        crate::util::Cached::new();
    if let Some(o) = CACHE.get(std::time::Duration::from_secs(5)) {
        return o;
    }
    let o = procfs::socket_owners();
    CACHE.set(o.clone());
    o
}

pub fn listening_sockets(containers: Option<&[ContainerInfo]>) -> Vec<ListeningSocket> {
    let owners = owners();
    let mut sockets: Vec<ListeningSocket> = procfs::read_listening_sockets()
        .into_iter()
        .map(|raw| {
            let owner = owners.get(&raw.inode);
            let container = containers.and_then(|list| {
                list.iter()
                    .find(|c| c.ports.iter().any(|p| p.host_port == Some(raw.port)))
                    .map(|c| c.name.clone())
            });
            ListeningSocket {
                protocol: raw.protocol,
                address: raw.address,
                port: raw.port,
                exposed: !raw.loopback,
                pid: owner.map(|(pid, _)| *pid),
                process: owner.map(|(_, name)| name.clone()),
                container,
                unit: None,
                unit_scope: None,
                service: None,
            }
        })
        .collect();

    sockets.sort_by(|a, b| (!a.exposed, a.port, a.protocol).cmp(&(!b.exposed, b.port, b.protocol)));
    sockets.dedup_by(|a, b| a.port == b.port && a.protocol == b.protocol && a.address == b.address);
    sockets
}

/// Conexiones activas con el proceso propietario (si es del usuario).
pub fn connections() -> Vec<Connection> {
    let owners = owners();
    let mut list: Vec<Connection> = procfs::read_connections()
        .into_iter()
        .map(|c| {
            let owner = owners.get(&c.inode);
            Connection {
                protocol: c.protocol,
                service: well_known(c.remote_port),
                local: c.local,
                local_port: c.local_port,
                remote: c.remote,
                remote_port: c.remote_port,
                state: c.state,
                pid: owner.map(|(p, _)| *p),
                process: owner.map(|(_, n)| n.clone()),
            }
        })
        .collect();
    list.sort_by(|a, b| (&a.process, a.remote_port).cmp(&(&b.process, b.remote_port)));
    list
}

/// Servicio de systemd de un proceso según su cgroup
/// (`…/user@1000.service/app.slice/foo.service` → `foo.service`, usuario).
/// Las apps abiertas desde el escritorio (`*.scope`) no cuentan.
pub fn unit_of_pid(pid: u32) -> Option<(String, crate::domain::service::ServiceScope)> {
    let cg = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    parse_cgroup_unit(&cg)
}

pub fn parse_cgroup_unit(cg: &str) -> Option<(String, crate::domain::service::ServiceScope)> {
    use crate::domain::service::ServiceScope;
    let path = cg.lines().find_map(|l| l.strip_prefix("0::"))?;
    let last = path.rsplit('/').next()?;
    if !last.ends_with(".service") || last.starts_with("user@") {
        return None;
    }
    let scope = if path.contains("/user@") {
        ServiceScope::User
    } else {
        ServiceScope::System
    };
    Some((last.to_owned(), scope))
}

/// Estado de UFW a partir de sus archivos de configuración (legibles sin root).
pub fn firewall_status() -> crate::domain::security::FirewallStatus {
    let conf = std::fs::read_to_string("/etc/ufw/ufw.conf").ok();
    let defaults = std::fs::read_to_string("/etc/default/ufw").unwrap_or_default();
    let value = |text: &str, key: &str| {
        text.lines()
            .find_map(|l| l.trim().strip_prefix(key))
            .map(|v| v.trim_matches(|c| c == '"' || c == ' ').to_owned())
            .unwrap_or_default()
    };
    crate::domain::security::FirewallStatus {
        installed: conf.is_some(),
        active: conf
            .as_deref()
            .is_some_and(|c| value(c, "ENABLED=") == "yes"),
        blocks_incoming: matches!(
            value(&defaults, "DEFAULT_INPUT_POLICY=").as_str(),
            "DROP" | "REJECT"
        ),
    }
}

/// Servicio conocido asociado a un puerto (para explicar el riesgo).
pub fn well_known(port: u16) -> Option<&'static str> {
    Some(match port {
        21 => "FTP",
        22 => "SSH",
        23 => "Telnet",
        25 => "SMTP",
        53 => "DNS",
        80 => "HTTP",
        111 => "rpcbind",
        139 | 445 => "SMB/Samba",
        443 => "HTTPS",
        631 => "CUPS",
        1433 => "SQL Server",
        1521 => "Oracle",
        1716..=1764 => "KDE Connect/GSConnect",
        2375 | 2376 => "API de Docker",
        3000 => "Servidor de desarrollo",
        3306 => "MySQL",
        3389 => "RDP",
        5353 => "mDNS (Avahi)",
        5432 => "PostgreSQL",
        5672 => "RabbitMQ",
        5900..=5910 => "VNC",
        5938 => "TeamViewer",
        6379 => "Redis",
        7070 => "AnyDesk",
        8080 => "HTTP alternativo",
        9200 => "Elasticsearch",
        11211 => "Memcached",
        18083 => "VirtualBox Web",
        27017 => "MongoDB",
        _ => return None,
    })
}

/// Puertos de bases de datos y paneles que nunca deberían verse desde la red.
pub fn is_sensitive(port: u16) -> bool {
    matches!(
        port,
        25 | 1433 | 1521 | 2375 | 2376 | 3306 | 5432 | 6379 | 9200 | 11211 | 27017 | 5984 | 8086
    )
}

/// Puertos de acceso remoto.
pub fn is_remote_access(port: u16) -> bool {
    matches!(port, 22 | 23 | 3389 | 5900..=5910 | 5938 | 7070 | 18083)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::domain::service::ServiceScope;

    #[test]
    fn units_from_cgroup() {
        assert_eq!(
            parse_cgroup_unit(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/vite-dev.service\n"
            ),
            Some(("vite-dev.service".into(), ServiceScope::User))
        );
        assert_eq!(
            parse_cgroup_unit("0::/system.slice/cups.service\n"),
            Some(("cups.service".into(), ServiceScope::System))
        );
        assert_eq!(
            parse_cgroup_unit(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-code-1234.scope\n"
            ),
            None
        );
    }
}

#[cfg(test)]
mod bench {
    #[test]
    #[ignore = "coste de las consultas de red: cargo test bench_ports -- --ignored --nocapture"]
    fn bench_ports() {
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let _ = super::connections();
        }
        println!("connections: {:.1} ms", t.elapsed().as_secs_f64() * 200.0);
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let _ = super::listening_sockets(None);
        }
        println!(
            "listening_sockets: {:.1} ms",
            t.elapsed().as_secs_f64() * 200.0
        );
    }
}
