//! Sistema: actualización, endurecimiento del kernel, auditoría de sudo,
//! registros rotados y puntos de restauración (Timeshift).

use super::*;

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

pub(super) fn system_update() -> (bool, String, String, Option<u64>) {
    let mut log = String::new();
    let mut ok = true;
    let mut step = |name: &str, program: &str, args: &[&str], timeout: Duration, required: bool| {
        let out = process::run(program, args, timeout);
        log.push_str(&format!(
            "── {name}: {}\n{}\n",
            if out.success { "OK" } else { "ERROR" },
            out.output
        ));
        if required && !out.success {
            ok = false;
        }
    };
    step("apt update", "apt-get", &["-q", "update"], 10 * MIN, true);
    step(
        "apt upgrade",
        "apt-get",
        &[
            "-y",
            "-q",
            "-o",
            "Dpkg::Options::=--force-confdef",
            "-o",
            "Dpkg::Options::=--force-confold",
            "upgrade",
        ],
        60 * MIN,
        true,
    );
    if process::exists("snap") {
        step("snap refresh", "snap", &["refresh"], 30 * MIN, false);
    }
    if process::exists("flatpak") {
        step(
            "flatpak update",
            "flatpak",
            &["update", "--system", "--noninteractive", "-y"],
            30 * MIN,
            false,
        );
    }
    let reboot = Path::new("/var/run/reboot-required").exists();
    let msg = match (ok, reboot) {
        (true, true) => "Sistema actualizado. Hay que reiniciar para aplicar todos los parches",
        (true, false) => "Sistema actualizado",
        (false, _) => "La actualización terminó con errores (ver detalle)",
    };
    (ok, msg.into(), log, Some(0))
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
