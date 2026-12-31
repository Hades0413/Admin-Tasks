//! Sistema: actualización, endurecimiento del kernel, auditoría de sudo,
//! registros rotados y puntos de restauración (Timeshift).

use super::*;
use crate::domain::apt;

pub(super) const TIMESHIFT_CONFIG: &str = "/etc/timeshift/timeshift.json";

/// Crea un punto de restauración solo si Timeshift ya está configurado (disco y
/// tipo elegidos por el usuario); nunca deja que elija un disco por su cuenta.
pub(super) fn timeshift_create() -> (bool, String, String, Option<u64>) {
    if !Path::new(TIMESHIFT_CONFIG).exists() {
        return (
            false,
            "Timeshift no está configurado: ábrelo una vez y elige el disco y el tipo RSYNC".into(),
            String::new(),
            Some(0),
        );
    }
    done(
        process::run(
            "timeshift",
            &["--create", "--comments", "Admin Tasks", "--scripted"],
            60 * MIN,
        ),
        "Punto de restauración creado",
    )
}

/// Reglas de sudo arriesgadas (NOPASSWD, ALL sin contraseña, includes).
pub(super) fn sudo_audit() -> (bool, String, String, Option<u64>) {
    let mut files = vec![std::path::PathBuf::from("/etc/sudoers")];
    if let Ok(dir) = fs::read_dir("/etc/sudoers.d") {
        files.extend(dir.flatten().map(|e| e.path()));
    }
    let mut findings = Vec::new();
    for f in &files {
        let Ok(content) = fs::read_to_string(f) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            let l = line.trim();
            if l.starts_with('#') || l.is_empty() {
                continue;
            }
            if l.contains("NOPASSWD")
                || l.contains("!authenticate")
                || l.contains("Defaults !")
                || l.contains("timestamp_timeout=-1")
            {
                findings.push(format!("{}:{}: {l}", f.display(), i + 1));
            }
        }
    }
    let msg = if findings.is_empty() {
        "Sin reglas de sudo sin contraseña".to_owned()
    } else {
        format!("{} reglas de sudo a revisar", findings.len())
    };
    (true, msg, findings.join("\n"), Some(0))
}

pub(super) fn rotated_logs() -> fs_clean::CleanStats {
    let mut stats = fs_clean::CleanStats::default();
    let walker = walkdir::WalkDir::new("/var/log")
        .max_depth(3)
        .follow_links(false);
    let week = 7 * DAY;
    for entry in walker
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
    {
        let name = entry.file_name().to_string_lossy();
        if !fs_clean::is_rotated_log(&name) || entry.path().starts_with("/var/log/journal") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let old = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|d| d >= week);
        if old && fs::remove_file(entry.path()).is_ok() {
            stats.files += 1;
            stats.bytes += meta.len();
        }
    }
    stats
}

/// Qué actualización de apt se aplica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AptUpgrade {
    /// `upgrade`: nunca instala paquetes nuevos ni quita ninguno.
    Safe,
    /// `full-upgrade`: también instala y quita (solo tras confirmarlo).
    Full,
}

impl AptUpgrade {
    fn command(self) -> &'static str {
        match self {
            Self::Safe => "upgrade",
            Self::Full => "full-upgrade",
        }
    }
}

pub(super) struct UpdateOutcome {
    pub ok: bool,
    pub message: String,
    pub log: String,
    pub kept_back: u32,
}

/// Registro de los pasos de una actualización.
#[derive(Default)]
struct Steps {
    log: String,
    failed: bool,
}

impl Steps {
    /// Ejecuta un paso y devuelve su salida completa (el registro guarda la cola).
    fn run(
        &mut self,
        name: &str,
        program: &str,
        args: &[&str],
        timeout: Duration,
        required: bool,
    ) -> Outcome {
        let out = process::run_full(program, args, timeout);
        self.note(name, out.success, &process::tail(&out.output));
        self.failed |= required && !out.success;
        out
    }

    fn note(&mut self, name: &str, ok: bool, detail: &str) {
        let state = if ok { "OK" } else { "ERROR" };
        self.log
            .push_str(&format!("── {name}: {state}\n{detail}\n"));
    }
}

/// Paquetes protegidos que quitaría la simulación de `apt-get`.
fn protected_removals(simulation: &str) -> Vec<&str> {
    apt::removals(simulation)
        .filter(|p| PROTECTED_PACKAGES.contains(&apt::package_name(p)))
        .collect()
}

/// La completa puede quitar paquetes: se simula con los índices recién
/// descargados y no se sigue si rompería el sistema (o si no se puede saber).
fn full_upgrade_is_safe(steps: &mut Steps) -> bool {
    let sim = steps.run(
        "apt simulación",
        "apt-get",
        &["-s", "full-upgrade"],
        10 * MIN,
        true,
    );
    let protected = protected_removals(&sim.output);
    if !protected.is_empty() {
        let detail = format!("se quitarían paquetes esenciales: {}", protected.join(", "));
        steps.note("protección", false, &detail);
        steps.failed = true;
    }
    sim.success && protected.is_empty()
}

fn apt_upgrade(steps: &mut Steps, mode: AptUpgrade) -> u32 {
    steps.run("apt update", "apt-get", &["-q", "update"], 10 * MIN, true);
    if mode == AptUpgrade::Full && !full_upgrade_is_safe(steps) {
        return 0;
    }
    let out = steps.run(
        &format!("apt {}", mode.command()),
        "apt-get",
        &[
            "-y",
            "-q",
            "-o",
            "Dpkg::Options::=--force-confdef",
            "-o",
            "Dpkg::Options::=--force-confold",
            mode.command(),
        ],
        60 * MIN,
        true,
    );
    apt::kept_back(&out.output)
}

fn update_message(mode: AptUpgrade, ok: bool, reboot: bool, kept_back: u32) -> String {
    if !ok {
        return "La actualización terminó con errores (ver detalle)".into();
    }
    let packages = match kept_back {
        1 => "queda 1 paquete retenido".to_owned(),
        n => format!("quedan {n} paquetes retenidos"),
    };
    let mut msg = match (kept_back, mode) {
        (0, _) => "Sistema actualizado".to_owned(),
        (_, AptUpgrade::Safe) => {
            format!("Sistema actualizado, pero {packages}: revisa la actualización completa")
        }
        (_, AptUpgrade::Full) => format!("Sistema actualizado, pero {packages}"),
    };
    if reboot {
        msg.push_str(". Hay que reiniciar para aplicar todos los parches");
    }
    msg
}

pub(super) fn system_update(mode: AptUpgrade) -> UpdateOutcome {
    let mut steps = Steps::default();
    let kept_back = apt_upgrade(&mut steps, mode);
    // La completa solo toca apt, que es lo que se confirmó.
    if mode == AptUpgrade::Safe {
        if process::exists("snap") {
            steps.run("snap refresh", "snap", &["refresh"], 30 * MIN, false);
        }
        if process::exists("flatpak") {
            steps.run(
                "flatpak update",
                "flatpak",
                &["update", "--system", "--noninteractive", "-y"],
                30 * MIN,
                false,
            );
        }
    }
    let reboot = Path::new("/var/run/reboot-required").exists();
    let ok = !steps.failed;
    UpdateOutcome {
        ok,
        message: update_message(mode, ok, reboot, kept_back),
        log: steps.log,
        kept_back,
    }
}

/// Punto de restauración y, solo si se creó bien, la actualización.
pub(super) fn snapshot_and_update(mode: AptUpgrade) -> UpdateOutcome {
    let (ok, msg, out, _) = timeshift_create();
    if !ok {
        return UpdateOutcome {
            ok,
            message: format!("No se actualizó: {msg}"),
            log: out,
            kept_back: 0,
        };
    }
    let update = system_update(mode);
    UpdateOutcome {
        message: format!("Punto de restauración creado. {}", update.message),
        log: format!("{out}\n{}", update.log),
        ..update
    }
}

/// Actualiza los snaps (botón «Actualizar» de Snap en la pestaña Actualizaciones).
pub(super) fn snap_refresh() -> (bool, String, String, Option<u64>) {
    if !process::exists("snap") {
        return (false, "Snap no está instalado".into(), String::new(), None);
    }
    let out = process::run("snap", &["refresh"], 30 * MIN);
    let msg = if out.success {
        "Snaps actualizados"
    } else {
        "No se pudieron actualizar los snaps (ver detalle)"
    };
    (out.success, msg.into(), out.output, Some(0))
}

pub(super) const HARDENING_FILE: &str = "/etc/sysctl.d/99-admin-tasks-hardening.conf";

pub(super) fn kernel_hardening() -> (bool, String, String, Option<u64>) {
    let content = "# Generado por Admin Tasks\n\
        kernel.kptr_restrict=1\n\
        kernel.dmesg_restrict=1\n\
        net.ipv4.conf.all.accept_redirects=0\n\
        net.ipv4.conf.default.accept_redirects=0\n\
        net.ipv6.conf.all.accept_redirects=0\n\
        net.ipv6.conf.default.accept_redirects=0\n\
        net.ipv4.conf.all.send_redirects=0\n\
        net.ipv4.conf.default.send_redirects=0\n\
        net.ipv4.conf.all.rp_filter=1\n\
        net.ipv4.tcp_syncookies=1\n\
        fs.protected_symlinks=1\n\
        fs.protected_hardlinks=1\n";
    if let Err(e) = fs::write(HARDENING_FILE, content) {
        return (
            false,
            format!("No se pudo escribir {HARDENING_FILE}: {e}"),
            String::new(),
            Some(0),
        );
    }
    let out = process::run("sysctl", &["--system"], MIN);
    (
        out.success,
        format!("Parámetros aplicados y guardados en {HARDENING_FILE}"),
        out.output,
        Some(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honest_update_messages() {
        let msg = |mode, kept| update_message(mode, true, false, kept);
        assert_eq!(msg(AptUpgrade::Safe, 0), "Sistema actualizado");
        assert_eq!(
            msg(AptUpgrade::Safe, 16),
            "Sistema actualizado, pero quedan 16 paquetes retenidos: revisa la actualización completa"
        );
        assert_eq!(
            msg(AptUpgrade::Full, 1),
            "Sistema actualizado, pero queda 1 paquete retenido"
        );
        assert!(update_message(AptUpgrade::Safe, true, true, 0).contains("reiniciar"));
        assert!(update_message(AptUpgrade::Full, false, false, 0).contains("errores"));
    }

    #[test]
    fn full_upgrade_never_removes_essentials() {
        let sim = "Remv linux-modules-nvidia [1]\nRemv gdm3 [46]\nRemv libc6:i386 [2.39]\n";
        assert_eq!(protected_removals(sim), ["gdm3", "libc6:i386"]);
    }
}
