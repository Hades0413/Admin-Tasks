//! Lista cerrada de tareas que el helper puede ejecutar como root.

use std::fs;
use std::path::Path;
use std::time::Duration;

use super::TaskReport;
use super::fs_clean::{self, DAY};
use super::process::{self, Outcome};
use crate::domain::apt::FullUpgrade;

mod disks;
mod packages;
mod system;
mod validate;

use disks::*;
use packages::*;
use system::*;
use validate::*;

const MIN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootTask {
    // ── Limpieza ──
    AptClean,
    AptAutoremove,
    DpkgResidual,
    JournalVacuum,
    TmpOld,
    CrashDumps,
    SnapOldRevisions,
    FlatpakUnused,
    RotatedLogs,
    // ── Mantenimiento ──
    SystemUpdate,
    /// `full-upgrade`: instala y quita lo que haga falta (con confirmación).
    SystemFullUpgrade(FullUpgrade),
    /// `snap refresh`: snapd rechaza al usuario sin terminal («access denied»).
    SnapRefresh,
    DpkgRepair,
    ResetFailed,
    Fstrim,
    DropCaches,
    // ── Seguridad ──
    EnableFirewall,
    KernelHardening,
    Lynis,
    Rkhunter,
    // ── Diagnóstico ──
    Smart(String),
    // ── Versiones de PHP ──
    PhpUse(String),
    PhpInstall(String),
    PhpPurge(String),
    // ── Cuentas ──
    GroupAdd(String, String),
    GroupRemove(String, String),
    UserLock(String),
    UserUnlock(String),
    SudoAudit,
    // ── Desinstalación completa ──
    AptPurge(String),
    /// Instalación pedida desde el asistente (paquete validado; se simula antes).
    AptInstall(String),
    /// Instalar un .deb local (ruta en la carpeta del usuario; se simula antes).
    AptInstallFile(String),
    // ── Discos ──
    /// Montar una partición al iniciar (entrada en /etc/fstab, por UUID).
    FstabAdd(String),
    /// Quitar una entrada de /etc/fstab creada por Admin Tasks.
    FstabRemove(String),
    /// Montar al iniciar una partición cuyo sistema de archivos udev no detecta
    /// (p. ej. disco con sectores dañados): se identifica como root y se usa su
    /// ruta estable por número de serie (`/dev/disk/by-id/…`).
    FstabAddDev(String),
    FstabRemoveDev(String),
    /// Cambiar el nombre (etiqueta) del sistema de archivos de una partición.
    DiskLabel(String, String),
    SnapRemove(String),
    FlatpakRemove(String),
    OptRemove(String),
    AptSourceRemove(String),
    KeyringRemove(String),
    // ── Puntos de restauración (Timeshift) ──
    TimeshiftCreate,
    /// Punto de restauración y, solo si se creó bien, actualización del sistema.
    SystemUpdateSnapshot,
    SystemFullUpgradeSnapshot(FullUpgrade),
    TimeshiftList,
    TimeshiftDelete(String),
}

impl RootTask {
    /// Convierte el identificador recibido por línea de comandos. Todo lo que
    /// no esté en esta lista se rechaza.
    pub fn parse(raw: &str) -> Result<Self, String> {
        Ok(match raw {
            "apt-clean" => Self::AptClean,
            "apt-autoremove" => Self::AptAutoremove,
            "dpkg-residual" => Self::DpkgResidual,
            "journal-vacuum" => Self::JournalVacuum,
            "tmp-old" => Self::TmpOld,
            "crash-dumps" => Self::CrashDumps,
            "snap-old-revisions" => Self::SnapOldRevisions,
            "flatpak-unused" => Self::FlatpakUnused,
            "rotated-logs" => Self::RotatedLogs,
            "system-update" => Self::SystemUpdate,
            "snap-refresh" => Self::SnapRefresh,
            "dpkg-repair" => Self::DpkgRepair,
            "reset-failed" => Self::ResetFailed,
            "fstrim" => Self::Fstrim,
            "drop-caches" => Self::DropCaches,
            "enable-firewall" => Self::EnableFirewall,
            "kernel-hardening" => Self::KernelHardening,
            "lynis" => Self::Lynis,
            "rkhunter" => Self::Rkhunter,
            "sudo-audit" => Self::SudoAudit,
            "timeshift-create" => Self::TimeshiftCreate,
            "system-update-snapshot" => Self::SystemUpdateSnapshot,
            "timeshift-list" => Self::TimeshiftList,
            other => {
                let (kind, arg) = other.split_once(':').ok_or_else(|| other.to_owned())?;
                match kind {
                    "system-full-upgrade" => Self::SystemFullUpgrade(
                        FullUpgrade::from_spec(arg).ok_or_else(|| other.to_owned())?,
                    ),
                    "system-full-upgrade-snapshot" => Self::SystemFullUpgradeSnapshot(
                        FullUpgrade::from_spec(arg).ok_or_else(|| other.to_owned())?,
                    ),
                    "smart" if is_block_device_name(arg) => Self::Smart(arg.to_owned()),
                    "php-use" if is_php_version(arg) => Self::PhpUse(arg.to_owned()),
                    "php-install" if is_php_version(arg) => Self::PhpInstall(arg.to_owned()),
                    "php-purge" if is_php_version(arg) => Self::PhpPurge(arg.to_owned()),
                    "apt-purge" if is_package_name(arg) => Self::AptPurge(arg.to_owned()),
                    "apt-install" if is_package_name(arg) => Self::AptInstall(arg.to_owned()),
                    "apt-install-file" if is_user_deb_path(arg) => {
                        Self::AptInstallFile(arg.to_owned())
                    }
                    "fstab-add" if is_fs_uuid(arg) => Self::FstabAdd(arg.to_owned()),
                    "fstab-remove" if is_fs_uuid(arg) => Self::FstabRemove(arg.to_owned()),
                    "fstab-add-dev" if is_partition_name(arg) => Self::FstabAddDev(arg.to_owned()),
                    "disk-label" => {
                        let (part, label) = arg.split_once(':').ok_or_else(|| other.to_owned())?;
                        if !is_partition_name(part) || !is_disk_label(label) {
                            return Err(other.to_owned());
                        }
                        Self::DiskLabel(part.to_owned(), label.to_owned())
                    }
                    "fstab-remove-dev" if is_partition_name(arg) => {
                        Self::FstabRemoveDev(arg.to_owned())
                    }
                    "timeshift-delete" if is_snapshot_name(arg) => {
                        Self::TimeshiftDelete(arg.to_owned())
                    }
                    "snap-remove" if is_snap_name(arg) => Self::SnapRemove(arg.to_owned()),
                    "flatpak-remove" if is_flatpak_id(arg) => Self::FlatpakRemove(arg.to_owned()),
                    "opt-remove" if is_plain_file_name(arg) => Self::OptRemove(arg.to_owned()),
                    "apt-source-remove" if is_plain_file_name(arg) => {
                        Self::AptSourceRemove(arg.to_owned())
                    }
                    "keyring-remove" if is_plain_file_name(arg) => {
                        Self::KeyringRemove(arg.to_owned())
                    }
                    "user-lock" if is_human_user(arg) => Self::UserLock(arg.to_owned()),
                    "user-unlock" if is_human_user(arg) => Self::UserUnlock(arg.to_owned()),
                    "group-add" | "group-remove" => {
                        let (user, group) = arg.split_once(':').ok_or_else(|| other.to_owned())?;
                        if !is_human_user(user) || !MANAGEABLE_GROUPS.contains(&group) {
                            return Err(other.to_owned());
                        }
                        if kind == "group-add" {
                            Self::GroupAdd(user.to_owned(), group.to_owned())
                        } else {
                            Self::GroupRemove(user.to_owned(), group.to_owned())
                        }
                    }
                    _ => return Err(other.to_owned()),
                }
            }
        })
    }

    pub fn id(&self) -> String {
        match self {
            Self::AptClean => "apt-clean".into(),
            Self::AptAutoremove => "apt-autoremove".into(),
            Self::DpkgResidual => "dpkg-residual".into(),
            Self::JournalVacuum => "journal-vacuum".into(),
            Self::TmpOld => "tmp-old".into(),
            Self::CrashDumps => "crash-dumps".into(),
            Self::SnapOldRevisions => "snap-old-revisions".into(),
            Self::FlatpakUnused => "flatpak-unused".into(),
            Self::RotatedLogs => "rotated-logs".into(),
            Self::SystemUpdate => "system-update".into(),
            Self::SystemFullUpgrade(a) => format!("system-full-upgrade:{}", a.to_spec()),
            Self::SnapRefresh => "snap-refresh".into(),
            Self::DpkgRepair => "dpkg-repair".into(),
            Self::ResetFailed => "reset-failed".into(),
            Self::Fstrim => "fstrim".into(),
            Self::DropCaches => "drop-caches".into(),
            Self::EnableFirewall => "enable-firewall".into(),
            Self::KernelHardening => "kernel-hardening".into(),
            Self::Lynis => "lynis".into(),
            Self::Rkhunter => "rkhunter".into(),
            Self::Smart(dev) => format!("smart:{dev}"),
            Self::PhpUse(v) => format!("php-use:{v}"),
            Self::PhpInstall(v) => format!("php-install:{v}"),
            Self::PhpPurge(v) => format!("php-purge:{v}"),
            Self::GroupAdd(u, g) => format!("group-add:{u}:{g}"),
            Self::GroupRemove(u, g) => format!("group-remove:{u}:{g}"),
            Self::UserLock(u) => format!("user-lock:{u}"),
            Self::UserUnlock(u) => format!("user-unlock:{u}"),
            Self::SudoAudit => "sudo-audit".into(),
            Self::AptPurge(p) => format!("apt-purge:{p}"),
            Self::AptInstall(p) => format!("apt-install:{p}"),
            Self::AptInstallFile(p) => format!("apt-install-file:{p}"),
            Self::FstabAdd(u) => format!("fstab-add:{u}"),
            Self::FstabRemove(u) => format!("fstab-remove:{u}"),
            Self::FstabAddDev(d) => format!("fstab-add-dev:{d}"),
            Self::FstabRemoveDev(d) => format!("fstab-remove-dev:{d}"),
            Self::DiskLabel(d, l) => format!("disk-label:{d}:{l}"),
            Self::SnapRemove(n) => format!("snap-remove:{n}"),
            Self::FlatpakRemove(i) => format!("flatpak-remove:{i}"),
            Self::OptRemove(d) => format!("opt-remove:{d}"),
            Self::AptSourceRemove(f) => format!("apt-source-remove:{f}"),
            Self::KeyringRemove(f) => format!("keyring-remove:{f}"),
            Self::TimeshiftCreate => "timeshift-create".into(),
            Self::SystemUpdateSnapshot => "system-update-snapshot".into(),
            Self::SystemFullUpgradeSnapshot(a) => {
                format!("system-full-upgrade-snapshot:{}", a.to_spec())
            }
            Self::TimeshiftList => "timeshift-list".into(),
            Self::TimeshiftDelete(n) => format!("timeshift-delete:{n}"),
        }
    }

    pub fn run(&self) -> TaskReport {
        let before = process::free_bytes("/");
        let mut kept_back = 0;
        let (ok, message, output, explicit_freed) = self.execute(&mut kept_back);
        let freed =
            explicit_freed.unwrap_or_else(|| process::free_bytes("/").saturating_sub(before));
        TaskReport {
            task: self.id(),
            ok,
            message,
            freed_bytes: freed,
            kept_back,
            output,
        }
    }

    fn execute(&self, kept_back: &mut u32) -> (bool, String, String, Option<u64>) {
        match self {
            Self::AptClean => {
                let a = process::run("apt-get", &["clean"], 5 * MIN);
                let b = process::run("apt-get", &["-q", "autoclean"], 5 * MIN);
                done(join(a, b), "Caché de paquetes .deb vaciada")
            }
            Self::AptAutoremove => done(
                process::run("apt-get", &["-y", "-q", "autoremove", "--purge"], 20 * MIN),
                "Paquetes huérfanos y kernels antiguos eliminados",
            ),
            Self::DpkgResidual => {
                let residual = residual_packages();
                if residual.is_empty() {
                    return (
                        true,
                        "No había configuraciones residuales".into(),
                        String::new(),
                        Some(0),
                    );
                }
                let mut args = vec!["-y", "-q", "purge"];
                args.extend(residual.iter().map(String::as_str));
                done(
                    process::run("apt-get", &args, 10 * MIN),
                    &format!("{} configuraciones residuales purgadas", residual.len()),
                )
            }
            Self::JournalVacuum => done(
                process::run(
                    "journalctl",
                    &["--vacuum-time=2weeks", "--vacuum-size=500M"],
                    5 * MIN,
                ),
                "Journal reducido (máx. 2 semanas / 500 MB)",
            ),
            Self::TmpOld => {
                let excl = [
                    ".X11-unix",
                    ".ICE-unix",
                    ".font-unix",
                    ".XIM-unix",
                    "systemd-private-",
                    "snap-private-tmp",
                    ".Test-unix",
                ];
                let a =
                    fs_clean::delete_older_than(Path::new("/tmp"), Some(10 * DAY), &excl, false);
                let b = fs_clean::delete_older_than(
                    Path::new("/var/tmp"),
                    Some(30 * DAY),
                    &["systemd-private-"],
                    false,
                );
                (
                    true,
                    format!(
                        "{} archivos temporales antiguos eliminados",
                        a.files + b.files
                    ),
                    String::new(),
                    Some(a.bytes + b.bytes),
                )
            }
            Self::CrashDumps => {
                let a = fs_clean::delete_older_than(Path::new("/var/crash"), None, &[], false);
                let b = fs_clean::delete_older_than(
                    Path::new("/var/lib/systemd/coredump"),
                    None,
                    &[],
                    false,
                );
                (
                    true,
                    format!("{} volcados de errores eliminados", a.files + b.files),
                    String::new(),
                    Some(a.bytes + b.bytes),
                )
            }
            Self::SnapOldRevisions => snap_old_revisions(),
            Self::FlatpakUnused => {
                if !process::exists("flatpak") {
                    return skipped("Flatpak no está instalado");
                }
                done(
                    process::run(
                        "flatpak",
                        &["uninstall", "--unused", "--noninteractive", "-y"],
                        10 * MIN,
                    ),
                    "Runtimes Flatpak sin uso eliminados",
                )
            }
            Self::RotatedLogs => {
                let stats = rotated_logs();
                (
                    true,
                    format!("{} logs rotados antiguos eliminados", stats.files),
                    String::new(),
                    Some(stats.bytes),
                )
            }
            Self::SystemUpdate => unpack(system_update(AptUpgrade::Safe), kept_back),
            Self::SystemFullUpgrade(a) => unpack(system_update(AptUpgrade::Full(a)), kept_back),
            Self::SystemUpdateSnapshot => unpack(snapshot_and_update(AptUpgrade::Safe), kept_back),
            Self::SystemFullUpgradeSnapshot(a) => {
                unpack(snapshot_and_update(AptUpgrade::Full(a)), kept_back)
            }
            Self::SnapRefresh => snap_refresh(),
            Self::DpkgRepair => {
                let a = process::run(
                    "dpkg",
                    &["--force-confdef", "--force-confold", "--configure", "-a"],
                    20 * MIN,
                );
                let b = process::run(
                    "apt-get",
                    &[
                        "-y",
                        "-q",
                        "-o",
                        "Dpkg::Options::=--force-confold",
                        "install",
                        "-f",
                    ],
                    20 * MIN,
                );
                done(join(a, b), "dpkg reconfigurado y dependencias reparadas")
            }
            Self::ResetFailed => done(
                process::run("systemctl", &["reset-failed"], MIN),
                "Estado de servicios fallidos reiniciado",
            ),
            Self::Fstrim => done(
                process::run("fstrim", &["--all", "--verbose"], 15 * MIN),
                "TRIM aplicado a los SSD",
            ),
            Self::DropCaches => {
                let _ = process::run("sync", &[], 2 * MIN);
                match fs::write("/proc/sys/vm/drop_caches", "3") {
                    Ok(()) => (
                        true,
                        "Caché de página del kernel vaciada".into(),
                        String::new(),
                        Some(0),
                    ),
                    Err(e) => (
                        false,
                        format!("No se pudo vaciar la caché: {e}"),
                        String::new(),
                        Some(0),
                    ),
                }
            }
            Self::EnableFirewall => {
                if !process::exists("ufw") {
                    return (
                        false,
                        "UFW no está instalado (sudo apt install --no-install-recommends ufw)"
                            .into(),
                        String::new(),
                        Some(0),
                    );
                }
                let steps = [
                    process::run("ufw", &["default", "deny", "incoming"], MIN),
                    process::run("ufw", &["default", "allow", "outgoing"], MIN),
                    // KDE Connect / GSConnect siguen funcionando en la red local.
                    process::run("ufw", &["allow", "1714:1764/tcp"], MIN),
                    process::run("ufw", &["allow", "1714:1764/udp"], MIN),
                    process::run("ufw", &["--force", "enable"], MIN),
                ];
                let ok = steps.iter().all(|s| s.success);
                let output = steps
                    .iter()
                    .map(|s| s.output.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                (
                    ok,
                    if ok {
                        "Cortafuegos activado: entrante denegado por defecto".into()
                    } else {
                        "UFW devolvió errores".into()
                    },
                    output,
                    Some(0),
                )
            }
            Self::KernelHardening => kernel_hardening(),
            Self::Lynis => {
                if !process::exists("lynis") {
                    return (
                        false,
                        "Lynis no está instalado (sudo apt install --no-install-recommends lynis)"
                            .into(),
                        String::new(),
                        Some(0),
                    );
                }
                let out = process::run(
                    "lynis",
                    &["audit", "system", "--quick", "--no-colors", "--quiet"],
                    20 * MIN,
                );
                let index = fs::read_to_string("/var/log/lynis-report.dat")
                    .ok()
                    .and_then(|r| {
                        r.lines()
                            .find_map(|l| l.strip_prefix("hardening_index=").map(str::to_owned))
                    });
                let msg = index
                    .map(|i| format!("Índice de endurecimiento de Lynis: {i}/100"))
                    .unwrap_or_else(|| "Auditoría de Lynis completada".into());
                (true, msg, out.output, Some(0))
            }
            Self::Rkhunter => {
                if !process::exists("rkhunter") {
                    return (
                        false,
                        "rkhunter no está instalado (sudo apt install --no-install-recommends rkhunter)".into(),
                        String::new(),
                        Some(0),
                    );
                }
                let out = process::run(
                    "rkhunter",
                    &["--check", "--sk", "--rwo", "--nocolors"],
                    30 * MIN,
                );
                let warnings = out
                    .output
                    .lines()
                    .filter(|l| l.starts_with("Warning"))
                    .count();
                let msg = if warnings == 0 {
                    "rkhunter no encontró avisos".to_owned()
                } else {
                    format!(
                        "rkhunter: {warnings} avisos (revisa el detalle; muchos son falsos positivos)"
                    )
                };
                (true, msg, out.output, Some(0))
            }
            Self::PhpUse(v) => php_use(v),
            Self::GroupAdd(u, g) => done(
                process::run("gpasswd", &["-a", u, g], MIN),
                &format!("{u} añadido a {g} (efectivo al volver a iniciar sesión)"),
            ),
            Self::GroupRemove(u, g) => done(
                process::run("gpasswd", &["-d", u, g], MIN),
                &format!("{u} ya no está en {g} (efectivo al volver a iniciar sesión)"),
            ),
            Self::UserLock(u) => done(
                process::run("usermod", &["--lock", "--expiredate", "1", u], MIN),
                &format!("Cuenta {u} bloqueada"),
            ),
            Self::UserUnlock(u) => done(
                process::run("usermod", &["--unlock", "--expiredate", "", u], MIN),
                &format!("Cuenta {u} desbloqueada"),
            ),
            Self::SudoAudit => sudo_audit(),
            Self::AptPurge(p) => apt_purge(p),
            Self::AptInstall(p) => apt_install(p),
            Self::AptInstallFile(p) => apt_install(p),
            Self::FstabAdd(u) => fstab_add(u),
            Self::FstabRemove(u) => fstab_remove(u),
            Self::FstabAddDev(d) => fstab_add_dev(d),
            Self::FstabRemoveDev(d) => fstab_remove_dev(d),
            Self::DiskLabel(d, l) => disk_label(d, l),
            Self::SnapRemove(n) => {
                if !Path::new("/snap").join(n).exists() {
                    return (
                        false,
                        format!("{n} no está instalado"),
                        String::new(),
                        Some(0),
                    );
                }
                done(
                    process::run("snap", &["remove", "--purge", n], 10 * MIN),
                    &format!("Snap {n} eliminado con sus datos"),
                )
            }
            Self::FlatpakRemove(i) => done(
                process::run(
                    "flatpak",
                    &[
                        "uninstall",
                        "--system",
                        "--noninteractive",
                        "-y",
                        "--delete-data",
                        i,
                    ],
                    10 * MIN,
                ),
                &format!("Flatpak {i} eliminado con sus datos"),
            ),
            Self::OptRemove(d) => opt_remove(d),
            Self::AptSourceRemove(f) => apt_source_remove(f),
            Self::KeyringRemove(f) => keyring_remove(f),
            Self::TimeshiftCreate => timeshift_create(),
            Self::TimeshiftList => {
                let o = process::run("timeshift", &["--list", "--scripted"], 2 * MIN);
                (
                    o.success,
                    "Puntos de restauración".into(),
                    o.output,
                    Some(0),
                )
            }
            Self::TimeshiftDelete(n) => done(
                process::run(
                    "timeshift",
                    &["--delete", "--snapshot", n, "--scripted"],
                    30 * MIN,
                ),
                &format!("Punto de restauración {n} eliminado"),
            ),
            Self::PhpInstall(v) => done(
                process::run(
                    "apt-get",
                    &[
                        "-y",
                        "-q",
                        "install",
                        &format!("php{v}-cli"),
                        &format!("php{v}-common"),
                    ],
                    30 * MIN,
                ),
                &format!("PHP {v} instalado"),
            ),
            Self::PhpPurge(v) => {
                let pkgs = installed_with_prefix(&format!("php{v}"));
                if pkgs.is_empty() {
                    return skipped(&format!("No hay paquetes de PHP {v}"));
                }
                let mut args = vec!["-y", "-q", "purge"];
                args.extend(pkgs.iter().map(String::as_str));
                done(
                    process::run("apt-get", &args, 20 * MIN),
                    &format!("PHP {v} desinstalado ({} paquetes)", pkgs.len()),
                )
            }
            Self::Smart(dev) => {
                if !process::exists("smartctl") {
                    return (
                        false,
                        "smartmontools no está instalado (sudo apt install --no-install-recommends smartmontools)".into(),
                        String::new(),
                        Some(0),
                    );
                }
                let path = format!("/dev/{dev}");
                let out = process::run("smartctl", &["-a", "-j", &path], 2 * MIN);
                // smartctl usa bits en el código de salida para avisos; el JSON es lo que importa.
                let ok = out.output.trim_start().starts_with('{');
                (
                    ok,
                    if ok {
                        "Datos S.M.A.R.T. leídos".into()
                    } else {
                        "No se pudieron leer los datos S.M.A.R.T.".into()
                    },
                    out.output,
                    Some(0),
                )
            }
        }
    }
}

fn unpack(u: UpdateOutcome, kept_back: &mut u32) -> (bool, String, String, Option<u64>) {
    *kept_back = u.kept_back;
    (u.ok, u.message, u.log, Some(0))
}

fn done(o: Outcome, success_msg: &str) -> (bool, String, String, Option<u64>) {
    let msg = if o.success {
        success_msg.to_owned()
    } else {
        "La tarea terminó con errores (ver detalle)".to_owned()
    };
    (o.success, msg, o.output, None)
}

fn skipped(msg: &str) -> (bool, String, String, Option<u64>) {
    (true, msg.to_owned(), String::new(), Some(0))
}

fn join(a: Outcome, b: Outcome) -> Outcome {
    Outcome {
        success: a.success && b.success,
        output: format!("{}\n{}", a.output, b.output).trim().to_owned(),
    }
}

/// Paquetes cuya eliminación rompería el escritorio o la administración del equipo.
pub const PROTECTED_PACKAGES: &[&str] = &[
    "ubuntu-desktop",
    "ubuntu-desktop-minimal",
    "ubuntu-minimal",
    "ubuntu-standard",
    "gnome-shell",
    "gdm3",
    "mutter",
    "gnome-session",
    "nautilus",
    "gnome-terminal",
    "ptyxis",
    "gnome-control-center",
    "gnome-settings-daemon",
    "network-manager",
    "netplan.io",
    "snapd",
    "apt",
    "dpkg",
    "sudo",
    "systemd",
    "systemd-sysv",
    "libc6",
    "bash",
    "coreutils",
    "policykit-1",
    "polkitd",
    "pkexec",
    "linux-generic",
    "linux-image-generic",
    "grub-efi-amd64",
    "grub-efi-amd64-signed",
    "shim-signed",
    "xwayland",
    "xserver-xorg-core",
    "pipewire",
    "wireplumber",
    "openssh-client",
    "ca-certificates",
    "admin-tasks",
    "login",
    "passwd",
    "util-linux",
    "mount",
    "e2fsprogs",
    "initramfs-tools",
];

// ── Instalación de .deb locales ──

// ── Discos: montar al iniciar ──

#[cfg(test)]
mod tests {
    use super::RootTask;

    #[test]
    fn disk_and_deb_validators() {
        use super::{is_fs_uuid, is_user_deb_path, mount_dir_name};
        assert!(is_fs_uuid("ba87ef65-9f17-45d0-8453-f847500c31dc"));
        assert!(is_fs_uuid("50CB-AA7C"));
        assert!(!is_fs_uuid("../etc"));
        assert!(!is_fs_uuid("abc;rm"));
        assert!(!is_fs_uuid("-1234567"));
        assert!(!is_user_deb_path("/etc/passwd"));
        assert!(!is_user_deb_path("/home/x/../../etc/a.deb"));
        assert!(!is_user_deb_path("/home/no-existe/paquete.deb"));
        assert_eq!(mount_dir_name("Datos", "abcd1234-0000"), "Datos");
        assert_eq!(
            mount_dir_name("Mi Disco/../x", "abcd1234-0000"),
            "Mi_Disco____x"
        );
        assert_eq!(mount_dir_name("", "abcd1234-0000"), "abcd1234");
        // Las tareas nuevas solo se aceptan con argumentos válidos
        assert!(RootTask::parse("fstab-add:ba87ef65-9f17-45d0-8453-f847500c31dc").is_ok());
        assert!(RootTask::parse("fstab-add:/dev/sda1").is_err());
        assert!(RootTask::parse("apt-install-file:/etc/shadow").is_err());
    }

    #[test]
    fn parses_only_whitelisted_tasks() {
        assert_eq!(RootTask::parse("apt-clean"), Ok(RootTask::AptClean));
        // «smart:» solo acepta discos que existen: se usa uno de esta máquina
        // (el CI no siempre tiene nvme0n1).
        let disk = std::fs::read_dir("/sys/block")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|n| ["sd", "nvme", "vd"].iter().any(|p| n.starts_with(p)));
        if let Some(disk) = disk {
            assert_eq!(
                RootTask::parse(&format!("smart:{disk}")).map(|t| t.id()),
                Ok(format!("smart:{disk}"))
            );
        }
        assert_eq!(
            RootTask::parse("php-use:8.3").map(|t| t.id()),
            Ok("php-use:8.3".into())
        );
        for ok in [
            "apt-purge:teamviewer",
            "snap-remove:chatgpt-desktop-linux",
            "flatpak-remove:org.vinegarhq.Sober",
            "opt-remove:FileZilla3",
            "apt-source-remove:teamviewer.list",
            "keyring-remove:steam.gpg",
            "timeshift-create",
            "system-update-snapshot",
            "timeshift-list",
            "timeshift-delete:2026-11-28_18-30-01",
        ] {
            assert_eq!(
                RootTask::parse(ok).map(|t| t.id()),
                Ok(ok.to_owned()),
                "{ok}"
            );
        }
        for bad in [
            "apt-purge:Bad Pkg",
            "system-full-upgrade",
            "system-full-upgrade-snapshot",
            "system-full-upgrade:ab",
            "system-full-upgrade:--force;",
            "apt-purge:-x",
            "opt-remove:../etc",
            "opt-remove:a/b",
            "apt-source-remove:../../etc/passwd",
            "keyring-remove:.hidden",
            "flatpak-remove:nodots",
            "snap-remove:UPPER",
            "timeshift-delete:2026-11-28",
            "timeshift-delete:2026-11-28_18-30-0a",
            "timeshift-delete:../../2026-11-28_1",
            "timeshift-delete:--all",
            "fstab-add-dev:../sda1",
            "fstab-add-dev:sda1;id",
            "fstab-add-dev:sda",
            "disk-label:sda1:con espacio",
            "disk-label:sda1:../x",
            "disk-label:sda1:demasiado-largo-para-ext4",
            "disk-label:sda1:",
            "fstab-remove-dev:zz9",
        ] {
            assert!(RootTask::parse(bad).is_err(), "{bad}");
        }
        for bad in [
            "php-use:8",
            "php-use:8.3;id",
            "php-purge:../x",
            "php-install:10.0.1",
            "php-use:",
        ] {
            assert!(RootTask::parse(bad).is_err(), "{bad}");
        }
        for bad in [
            "rm -rf /",
            "apt-clean;reboot",
            "smart:../../etc/passwd",
            "smart:sda;id",
            "",
            "APT-CLEAN",
            "smart:zz99",
        ] {
            assert!(RootTask::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ids_round_trip() {
        for id in [
            "apt-clean",
            "apt-autoremove",
            "dpkg-residual",
            "journal-vacuum",
            "tmp-old",
            "crash-dumps",
            "snap-old-revisions",
            "flatpak-unused",
            "rotated-logs",
            "system-update",
            "system-full-upgrade:;",
            "system-full-upgrade:ab/cd:i386;ef",
            "system-full-upgrade-snapshot:;ef",
            "snap-refresh",
            "dpkg-repair",
            "reset-failed",
            "fstrim",
            "drop-caches",
            "enable-firewall",
            "kernel-hardening",
            "lynis",
            "rkhunter",
        ] {
            assert_eq!(RootTask::parse(id).unwrap().id(), id);
        }
    }
}
