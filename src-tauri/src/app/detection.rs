//! Detección automática de servicios de desarrollo.
//!
//! Complementa el catálogo: recorre todas las unidades instaladas y añade
//! 1. las que coinciden con patrones de software de desarrollo conocido, y
//! 2. los servicios propios del usuario (archivos de unidad creados a mano en
//!    `/etc/systemd/system` o `~/.config/systemd/user`, no instalados por paquetes).

use std::collections::HashSet;

use crate::app::catalog::CatalogEntry;
use crate::domain::service::UnitStatus;

pub const CAT_DETECTED_OWN: &str = "Tus servicios";

/// (prefijo del nombre de unidad, nombre legible, categoría, puertos)
const PATTERNS: &[(&str, &str, &str, &[u16])] = &[
    // Bases de datos
    ("mariadb", "MariaDB", "Bases de datos", &[3306]),
    ("mysql", "MySQL", "Bases de datos", &[3306]),
    ("percona", "Percona Server", "Bases de datos", &[3306]),
    ("postgresql", "PostgreSQL", "Bases de datos", &[5432]),
    ("mongod", "MongoDB", "Bases de datos", &[27017]),
    ("redis", "Redis", "Bases de datos", &[6379]),
    ("valkey", "Valkey", "Bases de datos", &[6379]),
    ("keydb", "KeyDB", "Bases de datos", &[6379]),
    ("memcached", "Memcached", "Bases de datos", &[11211]),
    ("cassandra", "Cassandra", "Bases de datos", &[9042]),
    ("scylla", "ScyllaDB", "Bases de datos", &[9042]),
    ("neo4j", "Neo4j", "Bases de datos", &[7474, 7687]),
    ("couchdb", "CouchDB", "Bases de datos", &[5984]),
    ("couchbase", "Couchbase", "Bases de datos", &[8091]),
    ("influxdb", "InfluxDB", "Bases de datos", &[8086]),
    ("clickhouse", "ClickHouse", "Bases de datos", &[8123, 9000]),
    ("arangodb", "ArangoDB", "Bases de datos", &[8529]),
    ("rethinkdb", "RethinkDB", "Bases de datos", &[28015]),
    ("oracle", "Oracle Database", "Bases de datos", &[1521]),
    ("mssql", "SQL Server", "Bases de datos", &[1433]),
    ("db2", "IBM Db2", "Bases de datos", &[50000]),
    ("firebird", "Firebird", "Bases de datos", &[3050]),
    ("elasticsearch", "Elasticsearch", "Bases de datos", &[9200]),
    ("opensearch", "OpenSearch", "Bases de datos", &[9200]),
    ("meilisearch", "Meilisearch", "Bases de datos", &[7700]),
    ("typesense", "Typesense", "Bases de datos", &[8108]),
    ("etcd", "etcd", "Bases de datos", &[2379]),
    // Mensajería
    ("rabbitmq", "RabbitMQ", "Mensajería y colas", &[5672, 15672]),
    ("kafka", "Apache Kafka", "Mensajería y colas", &[9092]),
    ("zookeeper", "ZooKeeper", "Mensajería y colas", &[2181]),
    (
        "mosquitto",
        "Mosquitto (MQTT)",
        "Mensajería y colas",
        &[1883],
    ),
    ("emqx", "EMQX", "Mensajería y colas", &[1883]),
    ("nats", "NATS", "Mensajería y colas", &[4222]),
    ("activemq", "ActiveMQ", "Mensajería y colas", &[61616]),
    // Web, servidores de aplicaciones y CI
    ("nginx", "Nginx", "Web y CI/CD", &[80, 443]),
    ("apache2", "Apache", "Web y CI/CD", &[80, 443]),
    ("httpd", "Apache", "Web y CI/CD", &[80, 443]),
    ("lighttpd", "lighttpd", "Web y CI/CD", &[80]),
    ("caddy", "Caddy", "Web y CI/CD", &[80, 443]),
    ("traefik", "Traefik", "Web y CI/CD", &[80, 443]),
    ("haproxy", "HAProxy", "Web y CI/CD", &[80]),
    ("varnish", "Varnish", "Web y CI/CD", &[6081]),
    ("openresty", "OpenResty", "Web y CI/CD", &[80]),
    ("tomcat", "Apache Tomcat", "Web y CI/CD", &[8080]),
    ("wildfly", "WildFly", "Web y CI/CD", &[8080]),
    ("jboss", "JBoss", "Web y CI/CD", &[8080]),
    ("glassfish", "GlassFish", "Web y CI/CD", &[8080]),
    ("payara", "Payara", "Web y CI/CD", &[8080]),
    ("php", "PHP", "Web y CI/CD", &[]),
    ("gunicorn", "Gunicorn", "Web y CI/CD", &[]),
    ("uwsgi", "uWSGI", "Web y CI/CD", &[]),
    ("supervisor", "Supervisor", "Web y CI/CD", &[]),
    ("pm2", "PM2", "Web y CI/CD", &[]),
    ("jenkins", "Jenkins", "Web y CI/CD", &[8080]),
    ("gitlab", "GitLab", "Web y CI/CD", &[80]),
    ("gitea", "Gitea", "Web y CI/CD", &[3000]),
    ("forgejo", "Forgejo", "Web y CI/CD", &[3000]),
    (
        "actions.runner",
        "GitHub Actions runner",
        "Web y CI/CD",
        &[],
    ),
    ("gitlab-runner", "GitLab Runner", "Web y CI/CD", &[]),
    ("sonarqube", "SonarQube", "Web y CI/CD", &[9000]),
    ("nexus", "Nexus Repository", "Web y CI/CD", &[8081]),
    ("verdaccio", "Verdaccio", "Web y CI/CD", &[4873]),
    ("keycloak", "Keycloak", "Web y CI/CD", &[8080]),
    ("minio", "MinIO", "Web y CI/CD", &[9000]),
    ("mailhog", "MailHog", "Web y CI/CD", &[8025]),
    ("mailpit", "Mailpit", "Web y CI/CD", &[8025]),
    ("code-server", "code-server", "Web y CI/CD", &[8080]),
    ("jupyter", "Jupyter", "Web y CI/CD", &[8888]),
    // Observabilidad
    ("grafana", "Grafana", "Observabilidad", &[3000]),
    ("prometheus", "Prometheus", "Observabilidad", &[9090]),
    ("loki", "Loki", "Observabilidad", &[3100]),
    ("kibana", "Kibana", "Observabilidad", &[5601]),
    ("logstash", "Logstash", "Observabilidad", &[5044]),
    ("telegraf", "Telegraf", "Observabilidad", &[]),
    ("netdata", "Netdata", "Observabilidad", &[19999]),
    ("zabbix", "Zabbix", "Observabilidad", &[10050]),
    // IA local
    ("ollama", "Ollama", "IA local", &[11434]),
    ("localai", "LocalAI", "IA local", &[8080]),
    // Contenedores, orquestación y virtualización
    ("podman", "Podman", "Contenedores y virtualización", &[]),
    ("k3s", "k3s", "Contenedores y virtualización", &[6443]),
    (
        "kubelet",
        "kubelet",
        "Contenedores y virtualización",
        &[10250],
    ),
    (
        "microk8s",
        "MicroK8s",
        "Contenedores y virtualización",
        &[16443],
    ),
    ("lxd", "LXD", "Contenedores y virtualización", &[]),
    ("incus", "Incus", "Contenedores y virtualización", &[]),
    ("libvirt", "libvirt", "Contenedores y virtualización", &[]),
    (
        "virtqemud",
        "QEMU (libvirt)",
        "Contenedores y virtualización",
        &[],
    ),
    ("vbox", "VirtualBox", "Contenedores y virtualización", &[]),
    ("vmware", "VMware", "Contenedores y virtualización", &[]),
    ("consul", "Consul", "Contenedores y virtualización", &[8500]),
    ("nomad", "Nomad", "Contenedores y virtualización", &[4646]),
    ("vault", "Vault", "Contenedores y virtualización", &[8200]),
    // Red
    ("wg-quick", "WireGuard", "Red y acceso remoto", &[]),
    ("zerotier", "ZeroTier", "Red y acceso remoto", &[]),
    (
        "cloudflared",
        "Cloudflare Tunnel",
        "Red y acceso remoto",
        &[],
    ),
    ("ngrok", "ngrok", "Red y acceso remoto", &[]),
    ("xrdp", "xrdp (RDP)", "Red y acceso remoto", &[3389]),
    ("rustdesk", "RustDesk", "Red y acceso remoto", &[21118]),
    ("nordvpn", "NordVPN", "Red y acceso remoto", &[]),
    ("protonvpn", "Proton VPN", "Red y acceso remoto", &[]),
    ("me.proton.vpn", "Proton VPN", "Red y acceso remoto", &[]),
    ("gpd", "GlobalProtect", "Red y acceso remoto", &[]),
    ("samba", "Samba", "Red y acceso remoto", &[445]),
    ("smbd", "Samba", "Red y acceso remoto", &[445]),
    ("nfs-server", "Servidor NFS", "Red y acceso remoto", &[2049]),
    ("vsftpd", "vsftpd (FTP)", "Red y acceso remoto", &[21]),
    ("proftpd", "ProFTPD", "Red y acceso remoto", &[21]),
];

/// Tareas de mantenimiento de paquetes que coinciden con un patrón pero no son servicios.
const EXCLUDED: &[&str] = &[
    "phpsessionclean",
    "apache-htcacheclean",
    "mysql-backup",
    "postgresql-common",
];

/// Prefijos de unidades propias de Ubuntu/systemd que nunca son "tus servicios".
const SYSTEM_PREFIXES: &[&str] = &[
    "systemd-",
    "dbus",
    "snap",
    "getty",
    "serial-getty",
    "user@",
    "user-runtime-dir",
    "autovt",
    "container-getty",
    "gnome-",
    "org.gnome",
    "org.freedesktop",
    "xdg-",
    "pipewire",
    "wireplumber",
    "pulseaudio",
    "at-spi",
    "app-",
    "display-manager",
    "cloud-",
    "console-",
    "plymouth",
    "ua-",
    "ubuntu-",
    "apport",
    "whoopsie",
    "kerneloops",
    "rescue",
    "emergency",
    "sudo",
    "unattended",
    "apt-",
    "dpkg",
    "networkd",
    "NetworkManager",
    "wpa_",
    "ModemManager",
];

fn pretty(unit: &str) -> String {
    let base = unit
        .trim_end_matches(".service")
        .trim_end_matches(".socket");
    base.replace(['-', '_'], " ")
}

fn slug(unit: &str) -> String {
    unit.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// Servicio creado por el usuario: su archivo está en la ruta de administración
/// local y no es un enlace a una unidad de paquete.
fn is_own_unit(unit: &UnitStatus) -> bool {
    let Some(path) = unit.unit_file_path.as_deref() else {
        return false;
    };
    let local = path.starts_with("/etc/systemd/system/") || path.contains("/.config/systemd/user/");
    if !local
        || matches!(
            unit.unit_file_state.as_deref(),
            Some("alias" | "linked" | "linked-runtime" | "generated" | "transient")
        )
    {
        return false;
    }
    // Los subdirectorios (*.wants, *.d) contienen enlaces de habilitación, no unidades.
    let rel = path
        .rsplit_once("/systemd/system/")
        .or_else(|| path.rsplit_once("/systemd/user/"))
        .map(|(_, r)| r);
    rel.is_some_and(|r| !r.contains('/'))
        && std::fs::symlink_metadata(path)
            .map(|m| m.file_type().is_file())
            .unwrap_or(false)
}

/// Entradas detectadas a partir de las unidades instaladas que el catálogo no cubre.
pub fn detect(units: &[UnitStatus], covered: &HashSet<&str>) -> Vec<CatalogEntry> {
    let mut out: Vec<CatalogEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for unit in units {
        let name = unit.name.as_str();
        if covered.contains(name)
            || name.contains("@")
            || unit.load_state == "not-found"
            || unit.unit_file_state.as_deref() == Some("masked")
        {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if EXCLUDED.iter().any(|x| lower.starts_with(x)) {
            continue;
        }
        let known = PATTERNS
            .iter()
            .find(|(prefix, ..)| lower.starts_with(prefix));
        let own = known.is_none()
            && !SYSTEM_PREFIXES
                .iter()
                .any(|p| lower.starts_with(&p.to_ascii_lowercase()))
            && is_own_unit(unit);

        let (label, category, ports): (String, &str, &[u16]) = match (known, own) {
            (Some((_, label, cat, ports)), _) => {
                // Distingue variantes (php8.3-fpm, postgresql-16…) del nombre genérico.
                let shown = if pretty(name).to_lowercase() == label.to_lowercase() {
                    (*label).to_owned()
                } else {
                    format!("{label} · {}", pretty(name))
                };
                (shown, cat, ports)
            }
            (None, true) => (pretty(name), CAT_DETECTED_OWN, &[]),
            _ => continue,
        };
        if !seen.insert(name.to_owned()) {
            continue;
        }
        out.push(CatalogEntry {
            id: format!("auto-{}", slug(name)),
            name: label,
            category: category.to_owned(),
            units: vec![name.to_owned()],
            related: Vec::new(),
            ports: ports.to_vec(),
            scope: unit.scope,
            description: if unit.description.is_empty() {
                "Detectado automáticamente en este equipo.".to_owned()
            } else {
                unit.description.clone()
            },
            risk: None,
            auto_detected: true,
        });
    }
    out.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::service::ServiceScope;

    /// Contra el sistema real: `cargo test -- --ignored --nocapture detects_on_this_machine`.
    #[tokio::test]
    #[ignore]
    async fn detects_on_this_machine() {
        let systemd = crate::infra::systemd::SystemdClient::connect()
            .await
            .unwrap();
        let mut all = systemd.list_services(ServiceScope::System).await.unwrap();
        all.extend(systemd.list_services(ServiceScope::User).await.unwrap());
        let catalog = crate::app::catalog::Catalog::load().unwrap();
        for e in detect(&all, &catalog.covered_units()) {
            println!("{:<28} {:<40} {}", e.category, e.name, e.units[0]);
        }
    }

    fn unit(name: &str, path: Option<&str>) -> UnitStatus {
        UnitStatus {
            name: name.into(),
            description: String::new(),
            load_state: "loaded".into(),
            active_state: "inactive".into(),
            sub_state: "dead".into(),
            unit_file_state: Some("disabled".into()),
            unit_file_path: path.map(Into::into),
            scope: ServiceScope::System,
        }
    }

    #[test]
    fn detects_known_dev_software_not_in_catalog() {
        let units = vec![
            unit("rabbitmq-server.service", None),
            unit("php8.3-fpm.service", None),
            unit("mysql.service", None),
            unit("systemd-journald.service", None),
            unit("cups.service", None),
        ];
        let covered: HashSet<&str> = ["mysql.service"].into_iter().collect();
        let found = detect(&units, &covered);
        let names: Vec<&str> = found
            .iter()
            .flat_map(|e| e.units.iter().map(String::as_str))
            .collect();
        assert_eq!(names, ["rabbitmq-server.service", "php8.3-fpm.service"]);
        assert!(
            found
                .iter()
                .all(|e| e.auto_detected && e.id.starts_with("auto-"))
        );
        assert_eq!(found[0].category, "Mensajería y colas");
    }

    #[test]
    fn ignores_templates_and_masked() {
        let mut masked = unit("redis-server.service", None);
        masked.unit_file_state = Some("masked".into());
        let units = vec![unit("postgresql@16-main.service", None), masked];
        assert!(detect(&units, &HashSet::new()).is_empty());
    }
}
