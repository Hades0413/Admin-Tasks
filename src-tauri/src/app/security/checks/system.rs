use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::{CAT_SYSTEM, meta};
use crate::app::security::{ScanContext, SecurityCheck};
use crate::domain::security::{Finding, Severity};

// ── Secure Boot ─────────────────────────────────────────────────

pub struct SecureBoot;

const SECURE_BOOT_VAR: &str =
    "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";

const SETUP_MODE_VAR: &str =
    "/sys/firmware/efi/efivars/SetupMode-8be4df61-93ca-11d2-aa0d-00e098032b8c";
const MOK_DER: &str = "/var/lib/shim-signed/mok/MOK.der";

/// Variable EFI booleana (4 bytes de atributos + 1 byte de valor).
fn efi_flag(path: &str) -> Option<bool> {
    fs::read(path).ok().and_then(|b| b.get(4).map(|v| *v == 1))
}

/// Salida de un programa con argumentos fijos (vacía si falla).
fn output_of(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map(|o| {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            s
        })
        .unwrap_or_default()
}

/// Nombre legible del producto al que pertenece un módulo de terceros.
fn module_product(name: &str) -> &'static str {
    match name {
        n if n.starts_with("vbox") => "VirtualBox",
        n if n.starts_with("nvidia") => "NVIDIA",
        n if n.starts_with("v4l2loopback") => "cámara virtual (OBS)",
        n if n.starts_with("zfs") || n == "spl" => "ZFS",
        n if n.starts_with("wl") => "Wi-Fi Broadcom",
        n if n.starts_with("vmw") || n.starts_with("vmmon") || n.starts_with("vmnet") => "VMware",
        _ => "módulo de terceros",
    }
}

/// Módulos del kernel instalados fuera de los paquetes de Ubuntu (misc/updates/extra)
/// y si están firmados: con Secure Boot, los que no lo estén no se cargan.
fn third_party_modules() -> Vec<(String, Option<String>)> {
    let Ok(release) = fs::read_to_string("/proc/sys/kernel/osrelease") else {
        return Vec::new();
    };
    let base = PathBuf::from("/lib/modules").join(release.trim());
    let mut files = Vec::new();
    for sub in ["misc", "updates", "extra", "updates/dkms"] {
        for e in fs::read_dir(base.join(sub)).into_iter().flatten().flatten() {
            let p = e.path();
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.contains(".ko") {
                files.push(p);
            }
        }
    }
    let mut out: Vec<(String, Option<String>)> = files
        .iter()
        .map(|p| {
            let name = p
                .file_name()
                .map(|n| {
                    n.to_string_lossy()
                        .split(".ko")
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                })
                .unwrap_or_default();
            let signer = output_of(
                "/usr/sbin/modinfo",
                &["-F", "signer", &p.display().to_string()],
            );
            let signer = signer
                .lines()
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            (name, signer)
        })
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

impl SecurityCheck for SecureBoot {
    meta!("secure-boot", CAT_SYSTEM, "Secure Boot");

    fn run(&self, _ctx: &ScanContext) -> Vec<Finding> {
        let f = self.finding();
        if !Path::new("/sys/firmware/efi").exists() {
            return vec![f.fail(
                Severity::Medium,
                "El sistema arranca en modo BIOS heredado, sin Secure Boot",
            )
            .remediation("Secure Boot necesita arranque UEFI. Cambiar de BIOS heredado a UEFI suele exigir reinstalar el sistema, así que planifícalo para el próximo formateo.")];
        }
        match efi_flag(SECURE_BOOT_VAR) {
            Some(true) => vec![f.pass("Secure Boot está activado")],
            Some(false) => {
                // Qué dejaría de funcionar al activarlo y en qué orden prepararlo
                let modules = third_party_modules();
                let unsigned: Vec<&String> = modules
                    .iter()
                    .filter(|(_, s)| s.is_none())
                    .map(|(n, _)| n)
                    .collect();
                let mut details: Vec<String> = modules
                    .iter()
                    .map(|(n, signer)| match signer {
                        Some(s) => {
                            format!("{n} ({}): firmado por «{s}», funcionará", module_product(n))
                        }
                        None => format!(
                            "{n} ({}): SIN FIRMA, no se cargará con Secure Boot",
                            module_product(n)
                        ),
                    })
                    .collect();
                let setup_mode = efi_flag(SETUP_MODE_VAR) == Some(true);
                if setup_mode {
                    details.push("El firmware está en «modo configuración»: no tiene claves de Secure Boot cargadas".into());
                }

                let mut steps: Vec<String> = Vec::new();
                let mut commands: Vec<String> = vec!["mokutil --sb-state".into()];
                if !unsigned.is_empty() {
                    let mok = if Path::new(MOK_DER).exists() {
                        let t = output_of("/usr/bin/mokutil", &["--test-key", MOK_DER]);
                        Some(t.contains("already enrolled"))
                    } else {
                        None
                    };
                    if mok.is_none() {
                        steps.push("Crea tu clave para firmar módulos (MOK).".into());
                        commands.push("sudo update-secureboot-policy --new-key".into());
                    }
                    if mok != Some(true) {
                        steps.push("Inscribe tu clave para firmar módulos (MOK) en el firmware: el comando pide una contraseña de un solo uso; al reiniciar, en la pantalla azul de MokManager elige «Enroll MOK» y escríbela.".into());
                        commands.push(format!("sudo mokutil --import {MOK_DER}"));
                    }
                }
                let products: HashSet<&str> = unsigned.iter().map(|n| module_product(n)).collect();
                // DKMS firma al compilar si existe la clave MOK: se puede hacer ya
                if products.iter().any(|p| *p != "VirtualBox") {
                    steps.push("Vuelve a compilar los módulos de DKMS para que queden firmados con esa clave.".into());
                    commands.push("sudo dkms autoinstall".into());
                }
                if setup_mode {
                    steps.push("En la BIOS/UEFI restaura las claves de fábrica («Restore Factory Keys» o «Install default Secure Boot keys»).".into());
                }
                steps.push("Activa Secure Boot en la BIOS/UEFI. Ubuntu arranca igual: su cargador (shim) está firmado.".into());
                // VirtualBox solo firma sus módulos cuando Secure Boot ya está activo
                // (vboxdrv.sh: HAVE_SEC_BOOT), así que va después
                if products.contains("VirtualBox") {
                    steps.push("Ya con Secure Boot activo, recompila VirtualBox: firmará sus módulos con tu clave (hasta entonces no podrá arrancar máquinas virtuales).".into());
                    commands.push("sudo /sbin/vboxconfig".into());
                }
                let remediation = if steps.len() == 1 {
                    steps.remove(0)
                } else {
                    steps
                        .iter()
                        .enumerate()
                        .map(|(i, s)| format!("{}. {s}", i + 1))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                let summary = if unsigned.is_empty() {
                    "Secure Boot está desactivado: un bootkit podría cargarse antes que el sistema"
                        .to_owned()
                } else {
                    format!(
                        "Secure Boot está desactivado. Antes de activarlo hay que firmar {} módulo(s) o dejarán de funcionar",
                        unsigned.len()
                    )
                };
                vec![
                    f.fail(Severity::High, summary)
                        .details(details)
                        .remediation(remediation)
                        .commands(commands),
                ]
            }
            None => vec![f.error("No se pudo leer la variable EFI SecureBoot")],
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

/// Archivos donde se suele añadir algo al PATH (relativos a HOME o absolutos).
const PATH_SOURCES_HOME: &[&str] = &[
    ".bashrc",
    ".profile",
    ".bash_profile",
    ".bash_login",
    ".zshrc",
    ".zprofile",
    ".config/mise/config.toml",
    ".mise.toml",
];
/// Carpetas cuyos archivos también se cargan (configuración repartida).
const PATH_SOURCE_DIRS_HOME: &[&str] = &[".config/bash", ".bashrc.d", ".config/environment.d"];
const PATH_SOURCES_SYSTEM: &[&str] = &["/etc/environment", "/etc/profile", "/etc/bash.bashrc"];

/// Dónde se añade una ruta al PATH: «~/archivo:línea», «mise» o `None`.
pub(crate) fn where_defined(dir: &str, home: &std::path::Path) -> Option<String> {
    let home_s = home.display().to_string();
    // Lo que instala mise vive en su carpeta de datos: lo añade su activación
    if dir.starts_with(&format!("{home_s}/.local/share/mise/")) {
        return Some("mise".into());
    }
    let rel = dir.strip_prefix(&home_s).unwrap_or(dir);
    let variants = [
        dir.to_owned(),
        format!("$HOME{rel}"),
        format!("${{HOME}}{rel}"),
        format!("~{rel}"),
        format!("{{{{env.HOME}}}}{rel}"), // plantilla de mise
    ];
    let mut files: Vec<PathBuf> = PATH_SOURCES_HOME.iter().map(|f| home.join(f)).collect();
    for d in PATH_SOURCE_DIRS_HOME {
        let mut entries: Vec<PathBuf> = fs::read_dir(home.join(d))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        files.extend(entries);
    }
    files.extend(PATH_SOURCES_SYSTEM.iter().map(PathBuf::from));
    let mut profile_d: Vec<PathBuf> = fs::read_dir("/etc/profile.d")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    profile_d.sort();
    files.extend(profile_d);

    for file in files {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            if !line.trim_start().starts_with('#')
                && variants.iter().any(|v| line.contains(v.as_str()))
            {
                let shown = file.display().to_string().replacen(&home_s, "~", 1);
                return Some(format!("{shown}:{}", i + 1));
            }
        }
    }
    None
}

/// Carpetas de SDK que se crean al instalarlos (no son restos de nada).
fn pending_sdk(dir: &str) -> bool {
    [
        "/Android/Sdk",
        "/.pub-cache",
        "/flutter/",
        "/go/bin",
        "/.dotnet/tools",
        "/.cargo/bin",
    ]
    .iter()
    .any(|m| dir.contains(m))
}

/// Bloque que se añade a ~/.bashrc para quitar las entradas repetidas en cada prompt.
pub(crate) const DEDUPE_MARK: &str = "# >>> Admin Tasks: PATH sin entradas repetidas >>>";

fn bashrc_has_dedupe(home: &std::path::Path) -> bool {
    fs::read_to_string(home.join(".bashrc")).is_ok_and(|c| c.contains(DEDUPE_MARK))
}

impl SecurityCheck for PathHijack {
    meta!("path-hijack", CAT_SYSTEM, "Variable PATH");

    fn run(&self, ctx: &ScanContext) -> Vec<Finding> {
        let path = shell_path();
        let mut dangerous = Vec::new();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        let mut repeated: Vec<(&str, usize)> = Vec::new();
        for entry in path.split(':') {
            if !seen.insert(entry) {
                match repeated.iter_mut().find(|(e, _)| *e == entry) {
                    Some((_, n)) => *n += 1,
                    None => repeated.push((entry, 2)),
                }
                continue;
            }
            if entry.is_empty() || !entry.starts_with('/') {
                dangerous.push(format!(
                    "{entry:?}: ruta relativa (ejecuta binarios del directorio actual){}",
                    where_defined(entry, &ctx.home)
                        .map(|l| format!(", añadida en {l}"))
                        .unwrap_or_default()
                ));
                continue;
            }
            match fs::metadata(entry) {
                Ok(meta) => {
                    let mode = meta.permissions().mode();
                    if mode & 0o002 != 0 && mode & 0o1000 == 0 {
                        dangerous.push(format!(
                            "{entry}: escribible por cualquier usuario{}",
                            where_defined(entry, &ctx.home)
                                .map(|l| format!(", añadida en {l}"))
                                .unwrap_or_default()
                        ));
                    }
                }
                Err(_) => {
                    let sdk = if pending_sdk(entry) {
                        ", SDK aún sin instalar"
                    } else {
                        ""
                    };
                    missing.push(match where_defined(entry, &ctx.home) {
                        Some(loc) => format!("{entry} (añadida en {loc}{sdk})"),
                        None if sdk.is_empty() => entry.to_owned(),
                        None => format!("{entry} ({})", &sdk[2..]),
                    });
                }
            }
        }
        let mut out = Vec::new();
        if !dangerous.is_empty() {
            out.push(
                self.finding()
                    .fail(Severity::High, "El PATH permite suplantar comandos")
                    .details(dangerous)
                    .remediation("Quita esas entradas donde se añaden (indicado en cada una): cualquiera que pueda escribir en ellas puede poner un «ls» o «sudo» falso que tú ejecutarías sin saberlo."),
            );
        }
        if !missing.is_empty() {
            let all_sdk = missing.iter().all(|m| m.contains("SDK aún sin instalar"));
            out.push(
                Finding::new("path-missing", CAT_SYSTEM, "Carpetas inexistentes en PATH")
                    .fail(
                        Severity::Low,
                        if all_sdk {
                            format!("{} carpetas del PATH son de SDK que aún no has instalado", missing.len())
                        } else {
                            format!("{} carpetas del PATH no existen (programas desinstalados o aún sin instalar)", missing.len())
                        },
                    )
                    .details(missing)
                    .remediation(
                        "Si es de un SDK que vas a instalar (p. ej. Android), instálalo y desaparece. \
                         Si es de algo que ya no usas, quita la línea donde se añade (indicada en cada ruta). \
                         Mientras no exista no hace nada, pero si alguien la creara, sus comandos tendrían \
                         prioridad sobre los del sistema.",
                    ),
            );
        }
        if !repeated.is_empty() {
            let total: usize = repeated.iter().map(|(_, n)| n - 1).sum();
            let details: Vec<String> = repeated
                .iter()
                .map(|(e, n)| match where_defined(e, &ctx.home) {
                    Some(loc) if loc == "mise" => format!(
                        "{e} — {n} veces (la añade mise, una vez por cada versión instalada de la misma herramienta)"
                    ),
                    Some(loc) => format!("{e} — {n} veces (la añade {loc})"),
                    None => format!("{e} — {n} veces"),
                })
                .collect();
            let mut finding = Finding::new("path-duplicates", CAT_SYSTEM, "Entradas duplicadas en PATH")
                .fail(Severity::Low, format!("{total} entradas repetidas en el PATH"))
                .details(details)
                .remediation(
                    "No es un riesgo: solo alarga el PATH. Suele pasar cuando un archivo se carga dos veces \
                     o cuando una herramienta (como mise con varias versiones) añade la misma carpeta varias veces. \
                     «Quitar duplicados» añade a ~/.bashrc un bloque que las limpia en cada terminal \
                     (para deshacerlo, borra ese bloque).",
                );
            if ctx.home.join(".bashrc").exists() && !bashrc_has_dedupe(&ctx.home) {
                finding = finding.fix("path-dedupe", "Quitar duplicados");
            }
            out.push(finding);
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
