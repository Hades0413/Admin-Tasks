use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::{CAT_SYSTEM, meta};
use crate::app::security::{ScanContext, SecurityCheck};
use crate::domain::security::{Finding, Severity};

// ── Secure Boot ─────────────────────────────────────────────────

pub struct SecureBoot;

const SECURE_BOOT_VAR: &str =
    "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";

impl SecurityCheck for SecureBoot {
    meta!("secure-boot", CAT_SYSTEM, "Secure Boot");

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let f = self.finding();
        if !Path::new("/sys/firmware/efi").exists() {
            return vec![f.fail(
                Severity::Medium,
                "El sistema arranca en modo BIOS heredado, sin Secure Boot",
            )];
        }
        match fs::read(SECURE_BOOT_VAR) {
            // 4 bytes de atributos + 1 byte de valor.
            Ok(bytes) if bytes.get(4) == Some(&1) => vec![f.pass("Secure Boot está activado")],
            Ok(_) => vec![f
                .fail(Severity::High, "Secure Boot está desactivado: un bootkit podría cargarse antes que el sistema")
                .remediation("Actívalo en la BIOS/UEFI (restaurando las claves de fábrica). Ubuntu arranca con shim firmado.")
                .commands(["mokutil --sb-state"])],
            Err(_) => vec![f.error("No se pudo leer la variable EFI SecureBoot")],
        }
    }
}

// ── Cifrado de disco ────────────────────────────────────────────

pub struct DiskEncryption;

impl SecurityCheck for DiskEncryption {
    meta!("disk-encryption", CAT_SYSTEM, "Cifrado de disco");

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let encrypted: Vec<String> = fs::read_dir("/sys/block")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let uuid = fs::read_to_string(e.path().join("dm/uuid")).ok()?;
                uuid.starts_with("CRYPT-").then(|| {
                    fs::read_to_string(e.path().join("dm/name"))
                        .map(|n| n.trim().to_owned())
                        .unwrap_or_default()
                })
            })
            .collect();

        if encrypted.is_empty() {
            vec![self
                .finding()
                .fail(Severity::High, "No hay volúmenes LUKS: si roban el equipo se puede leer todo el disco")
                .remediation("Cifrar la raíz exige reinstalar. Mientras, guarda proyectos y secretos en un volumen LUKS o un contenedor gocryptfs.")
                .commands(["sudo apt install --no-install-recommends gocryptfs", "gocryptfs -init ~/Privado.enc"])]
        } else {
            vec![
                self.finding()
                    .pass("Volúmenes cifrados activos")
                    .details(encrypted),
            ]
        }
    }
}

// ── Endurecimiento del kernel ───────────────────────────────────

pub struct KernelHardening;

/// (clave sysctl, valor mínimo aceptable, ¿se compara como "igual"?, explicación)
const SYSCTLS: [(&str, i64, bool, &str); 11] = [
    ("kernel.randomize_va_space", 2, true, "ASLR completo"),
    (
        "kernel.kptr_restrict",
        1,
        false,
        "oculta direcciones del kernel",
    ),
    (
        "kernel.yama.ptrace_scope",
        1,
        false,
        "impide que un proceso espíe a otro",
    ),
    (
        "kernel.unprivileged_bpf_disabled",
        1,
        false,
        "BPF solo para root",
    ),
    (
        "fs.protected_symlinks",
        1,
        true,
        "protección de enlaces en /tmp",
    ),
    (
        "fs.protected_hardlinks",
        1,
        true,
        "protección de enlaces duros",
    ),
    ("net.ipv4.tcp_syncookies", 1, true, "mitiga SYN flood"),
    (
        "net.ipv4.conf.all.accept_redirects",
        0,
        true,
        "ignora redirecciones ICMP",
    ),
    (
        "net.ipv6.conf.all.accept_redirects",
        0,
        true,
        "ignora redirecciones ICMPv6",
    ),
    (
        "net.ipv4.conf.all.send_redirects",
        0,
        true,
        "no envía redirecciones",
    ),
    (
        "net.ipv4.conf.all.rp_filter",
        1,
        false,
        "filtro anti-spoofing",
    ),
];

fn read_sysctl(key: &str) -> Option<i64> {
    let path = format!("/proc/sys/{}", key.replace('.', "/"));
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

impl SecurityCheck for KernelHardening {
    meta!(
        "kernel-hardening",
        CAT_SYSTEM,
        "Parámetros de seguridad del kernel"
    );

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let mut bad = Vec::new();
        let mut fix = Vec::new();
        for (key, expected, exact, why) in SYSCTLS {
            let Some(value) = read_sysctl(key) else {
                continue;
            };
            let ok = if exact {
                value == expected
            } else {
                value >= expected
            };
            if !ok {
                bad.push(format!("{key} = {value} (recomendado {expected}: {why})"));
                fix.push(format!("{key}={expected}"));
            }
        }
        if bad.is_empty() {
            return vec![
                self.finding()
                    .pass("Todos los parámetros revisados tienen valores seguros"),
            ];
        }
        vec![
            self.finding()
                .fail(
                    Severity::Medium,
                    format!("{} parámetros sysctl mejorables", bad.len()),
                )
                .details(bad)
                .commands([
                    format!(
                        "printf '{}\\n' | sudo tee /etc/sysctl.d/99-hardening.conf",
                        fix.join("\\n")
                    ),
                    "sudo sysctl --system".to_owned(),
                ])
                .fix("kernel-hardening", "Aplicar valores seguros"),
        ]
    }
}

// ── AppArmor ────────────────────────────────────────────────────

pub struct AppArmor;

impl SecurityCheck for AppArmor {
    meta!("apparmor", CAT_SYSTEM, "AppArmor");

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        match fs::read_to_string("/sys/module/apparmor/parameters/enabled") {
            Ok(v) if v.trim() == "Y" => vec![self.finding().pass("AppArmor está activo")],
            _ => vec![
                self.finding()
                    .fail(Severity::High, "AppArmor no está activo")
                    .commands(["sudo systemctl enable --now apparmor"]),
            ],
        }
    }
}

// ── Actualizaciones ─────────────────────────────────────────────

pub struct PendingUpdates;

/// Extrae (actualizaciones totales, de seguridad) del mensaje de update-notifier,
/// sea cual sea el idioma: la primera cifra es el total y la de la línea que
/// menciona "secur"/"segur" es la de seguridad.
pub(crate) fn parse_updates_available(content: &str) -> (u32, u32) {
    let first_number = |line: &str| -> Option<u32> {
        line.split(|c: char| !c.is_ascii_digit())
            .find(|s| !s.is_empty())
            .and_then(|s| s.parse().ok())
    };
    let mut total = 0;
    let mut security = 0;
    for line in content.lines() {
        let lower = line.to_lowercase();
        if lower.contains("esm")
            || lower.contains("expanded security")
            || lower.contains("pro") && lower.contains("enable")
        {
            continue;
        }
        if let Some(n) = first_number(line) {
            if lower.contains("secur") || lower.contains("segur") {
                security = security.max(n);
            } else if total == 0 && (lower.contains("update") || lower.contains("actualiza")) {
                total = n;
            }
        }
    }
    (total, security)
}

impl SecurityCheck for PendingUpdates {
    meta!("pending-updates", CAT_SYSTEM, "Actualizaciones pendientes");

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let mut out = Vec::new();
        let (total, security) = fs::read_to_string("/var/lib/update-notifier/updates-available")
            .map(|c| parse_updates_available(&c))
            .unwrap_or((0, 0));

        if security > 0 {
            out.push(self.finding().fail(Severity::High, format!("{security} actualizaciones de seguridad sin instalar ({total} en total)")).commands(["sudo apt update && sudo apt full-upgrade"]).fix("system-update", "Actualizar ahora"));
        } else if total > 0 {
            out.push(
                self.finding()
                    .fail(Severity::Low, format!("{total} actualizaciones pendientes"))
                    .commands(["sudo apt update && sudo apt full-upgrade"])
                    .fix("system-update", "Actualizar ahora"),
            );
        } else {
            out.push(self.finding().pass("El sistema está al día"));
        }

        if Path::new("/var/run/reboot-required").exists() {
            let pkgs: Vec<String> = fs::read_to_string("/var/run/reboot-required.pkgs")
                .map(|c| {
                    c.lines()
                        .map(str::to_owned)
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .collect()
                })
                .unwrap_or_default();
            out.push(
                Finding::new("reboot-required", CAT_SYSTEM, "Reinicio pendiente")
                    .fail(
                        Severity::Medium,
                        "Hay parches (kernel o librerías) que no se aplican hasta reiniciar",
                    )
                    .details(pkgs),
            );
        }
        out
    }
}

pub struct AutomaticUpdates;

impl SecurityCheck for AutomaticUpdates {
    meta!(
        "auto-updates",
        CAT_SYSTEM,
        "Actualizaciones automáticas de seguridad"
    );

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let config = fs::read_to_string("/etc/apt/apt.conf.d/20auto-upgrades").unwrap_or_default();
        let enabled = config.lines().any(|l| {
            l.contains("Unattended-Upgrade")
                && l.contains("\"1\"")
                && !l.trim_start().starts_with("//")
        });
        let installed = Path::new("/usr/bin/unattended-upgrade").exists();
        if enabled && installed {
            vec![
                self.finding()
                    .pass("unattended-upgrades instala los parches de seguridad automáticamente"),
            ]
        } else {
            vec![
                self.finding()
                    .fail(
                        Severity::Medium,
                        "Los parches de seguridad no se instalan automáticamente",
                    )
                    .commands([
                        "sudo apt install --no-install-recommends unattended-upgrades",
                        "sudo dpkg-reconfigure -plow unattended-upgrades",
                    ]),
            ]
        }
    }
}

// ── Software fuera de soporte ───────────────────────────────────

pub struct EndOfLifeSoftware;

/// (prefijo de paquete, nombre, fin de soporte)
const EOL_PACKAGES: [(&str, &str, &str); 14] = [
    ("php5", "PHP 5", "2018"),
    ("php7.", "PHP 7", "2022"),
    ("php8.0", "PHP 8.0", "nov 2023"),
    ("php8.1", "PHP 8.1", "dic 2025"),
    ("python2", "Python 2", "2020"),
    ("postgresql-11", "PostgreSQL 11", "nov 2023"),
    ("postgresql-12", "PostgreSQL 12", "nov 2024"),
    ("postgresql-13", "PostgreSQL 13", "nov 2025"),
    ("mysql-server-5", "MySQL 5.x", "oct 2023"),
    ("mongodb-org-server", "MongoDB", "según versión"),
    (
        "openjdk-8-",
        "Java 8 (OpenJDK de Ubuntu)",
        "sin parches de terceros",
    ),
    ("openssl1.0", "OpenSSL 1.0", "2019"),
    ("libssl1.0", "OpenSSL 1.0", "2019"),
    ("nodejs", "Node.js del sistema", "según versión"),
];

fn installed_packages(status: &str) -> Vec<(String, String)> {
    status
        .split("\n\n")
        .filter_map(|block| {
            let mut name = None;
            let mut version = None;
            let mut installed = false;
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("Package: ") {
                    name = Some(v.to_owned());
                } else if let Some(v) = line.strip_prefix("Version: ") {
                    version = Some(v.to_owned());
                } else if line.starts_with("Status: ") {
                    installed = line.ends_with(" installed");
                }
            }
            installed.then_some((name?, version.unwrap_or_default()))
        })
        .collect()
}

fn major(version: &str) -> Option<u32> {
    let v = version.split(':').next_back()?;
    v.split(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())?
        .parse()
        .ok()
}

impl SecurityCheck for EndOfLifeSoftware {
    meta!(
        "eol-software",
        CAT_SYSTEM,
        "Software sin soporte de seguridad"
    );

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let Ok(status) = fs::read_to_string("/var/lib/dpkg/status") else {
            return vec![
                self.finding()
                    .error("No se pudo leer la base de datos de dpkg"),
            ];
        };
        let mut seen = HashSet::new();
        let mut details = Vec::new();
        let mut purge = Vec::new();
        for (pkg, version) in installed_packages(&status) {
            for (prefix, label, eol) in EOL_PACKAGES {
                if !pkg.starts_with(prefix) {
                    continue;
                }
                let eol_now = match prefix {
                    // MongoDB < 7 y Node < 20 están fuera de soporte.
                    "mongodb-org-server" => major(&version).is_some_and(|m| m < 7),
                    "nodejs" => major(&version).is_some_and(|m| m < 20),
                    _ => true,
                };
                if eol_now && seen.insert(label) {
                    details.push(format!(
                        "{label} ({pkg} {version}) — sin soporte desde {eol}"
                    ));
                    if prefix.ends_with('.')
                        || prefix.chars().last().is_some_and(|c| c.is_ascii_digit())
                    {
                        purge.push(format!("sudo apt purge '{prefix}*'"));
                    }
                }
            }
        }
        if details.is_empty() {
            return vec![
                self.finding()
                    .pass("No se detecta software de la lista de fin de vida"),
            ];
        }
        vec![self
            .finding()
            .fail(Severity::High, format!("{} componentes ya no reciben parches de seguridad", details.len()))
            .details(details)
            .remediation("Desinstálalos si no los usas o migra a una versión con soporte (o úsalos solo dentro de Docker).")
            .commands(purge)]
    }
}

// ── Cuentas privilegiadas ───────────────────────────────────────

pub struct PrivilegedAccounts;

impl SecurityCheck for PrivilegedAccounts {
    meta!("privileged-accounts", CAT_SYSTEM, "Cuentas con privilegios");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let mut out = Vec::new();
        let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
        let extra_root: Vec<String> = passwd
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split(':').collect();
                (f.len() > 3 && f[2] == "0" && f[0] != "root").then(|| f[0].to_owned())
            })
            .collect();
        if !extra_root.is_empty() {
            out.push(
                self.finding()
                    .fail(Severity::Critical, "Hay usuarios distintos de root con UID 0")
                    .details(extra_root)
                    .remediation("Una cuenta con UID 0 es root. Si no la creaste tú, trata el equipo como comprometido."),
            );
        }
        if ctx.in_group("docker") {
            out.push(
                Finding::new("docker-group", CAT_SYSTEM, "Usuario en el grupo docker")
                    .fail(Severity::Medium, format!("{} pertenece al grupo docker, que equivale a root sin contraseña", ctx.username))
                    .remediation("Es habitual en desarrollo. La alternativa segura es Docker rootless; como mínimo, no ejecutes paquetes npm/pip desconocidos.")
                    .commands(["dockerd-rootless-setuptool.sh install"]),
            );
        }
        if out.is_empty() {
            out.push(
                self.finding().pass(
                    "Solo root tiene UID 0 y el usuario no está en grupos equivalentes a root",
                ),
            );
        }
        out
    }
}

// ── PATH ────────────────────────────────────────────────────────

pub struct PathHijack;

/// PATH de una terminal nueva. La app puede haberse lanzado desde el menú
/// gráfico, cuyo PATH no incluye lo que añade ~/.bashrc, así que se pregunta a
/// una bash interactiva (con un marcador para ignorar lo que imprima el rc).
fn shell_path() -> String {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const MARK: &str = "__ADMIN_TASKS_PATH__";
    let child = Command::new("bash")
        .args(["-ic", &format!("printf '\\n{MARK}%s\\n' \"$PATH\"")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let fallback = || std::env::var("PATH").unwrap_or_default();
    let Ok(mut child) = child else {
        return fallback();
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                return fallback();
            }
        }
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        use std::io::Read;
        let _ = stdout.read_to_string(&mut out);
    }
    out.lines()
        .find_map(|l| l.strip_prefix(MARK))
        .map(str::to_owned)
        .unwrap_or_else(fallback)
}

/// Líneas de los archivos de la shell que mencionan una ruta (para decir dónde corregirla).
fn where_defined(dir: &str, home: &std::path::Path) -> Option<String> {
    let home_s = home.display().to_string();
    let variants = [
        dir.to_owned(),
        dir.replace(&home_s, "$HOME"),
        dir.replace(&home_s, "~"),
    ];
    for rc in [".bashrc", ".profile", ".bash_profile", ".zshrc"] {
        let Ok(content) = fs::read_to_string(home.join(rc)) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            if !line.trim_start().starts_with('#')
                && variants.iter().any(|v| line.contains(v.as_str()))
            {
                return Some(format!("~/{rc}:{}", i + 1));
            }
        }
    }
    None
}

impl SecurityCheck for PathHijack {
    meta!("path-hijack", CAT_SYSTEM, "Variable PATH");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let path = shell_path();
        let mut dangerous = Vec::new();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        let mut duplicates = 0;
        for entry in path.split(':') {
            if !seen.insert(entry) {
                duplicates += 1;
                continue;
            }
            if entry.is_empty() || !entry.starts_with('/') {
                dangerous.push(format!(
                    "{entry:?}: ruta relativa (ejecuta binarios del directorio actual)"
                ));
                continue;
            }
            match fs::metadata(entry) {
                Ok(meta) => {
                    let mode = meta.permissions().mode();
                    if mode & 0o002 != 0 && mode & 0o1000 == 0 {
                        dangerous.push(format!("{entry}: escribible por cualquier usuario"));
                    }
                }
                Err(_) => missing.push(match where_defined(entry, &ctx.home) {
                    Some(loc) => format!("{entry} (añadida en {loc})"),
                    None => entry.to_owned(),
                }),
            }
        }
        let mut out = Vec::new();
        if !dangerous.is_empty() {
            out.push(
                self.finding()
                    .fail(Severity::High, "El PATH permite suplantar comandos")
                    .details(dangerous)
                    .remediation("Elimina esas entradas de ~/.bashrc / ~/.profile."),
            );
        }
        if !missing.is_empty() {
            out.push(
                Finding::new("path-missing", CAT_SYSTEM, "Carpetas inexistentes en PATH")
                    .fail(Severity::Low, format!("{} carpetas del PATH no existen (restos de programas desinstalados)", missing.len()))
                    .details(missing)
                    .remediation("Borra esas líneas de tu ~/.bashrc. Si alguna carpeta llegara a crearse, los comandos que contenga tendrían prioridad sobre los del sistema."),
            );
        }
        if duplicates > 0 {
            out.push(
                Finding::new("path-duplicates", CAT_SYSTEM, "Entradas duplicadas en PATH")
                    .fail(Severity::Low, format!("{duplicates} entradas repetidas (se añaden varias veces en ~/.bashrc o ~/.profile)")),
            );
        }
        if out.is_empty() {
            out.push(
                self.finding()
                    .pass("PATH sin entradas relativas, inexistentes ni escribibles por otros"),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_english_and_spanish() {
        let en = "\n12 updates can be applied immediately.\n5 of these updates are standard security updates.\nTo see these additional updates run: apt list --upgradable\n";
        assert_eq!(parse_updates_available(en), (12, 5));
        let es = "Se pueden aplicar 3 actualizaciones de forma inmediata.\n1 de estas son actualizaciones de seguridad estándares.";
        assert_eq!(parse_updates_available(es), (3, 1));
        assert_eq!(parse_updates_available(""), (0, 0));
    }

    #[test]
    fn dpkg_status_parsing() {
        let status = "Package: php8.1-cli\nStatus: install ok installed\nVersion: 8.1.2-1\n\nPackage: foo\nStatus: deinstall ok config-files\nVersion: 1\n";
        assert_eq!(
            installed_packages(status),
            [("php8.1-cli".to_owned(), "8.1.2-1".to_owned())]
        );
        assert_eq!(major("1:7.0.43"), Some(7));
        assert_eq!(major("18.19.1+dfsg-6"), Some(18));
    }
}
