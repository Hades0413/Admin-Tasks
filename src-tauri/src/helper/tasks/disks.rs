//! Discos: montar al iniciar (/etc/fstab con copia y verificación), identificar
//! sistemas de archivos y cambiar su nombre.

use super::*;

pub(super) const FSTAB: &str = "/etc/fstab";

pub(super) const FSTAB_MARK: &str = "# admin-tasks";

/// Sistemas de archivos que se pueden montar al iniciar desde aquí.
pub(super) const AUTOMOUNT_FS: &[&str] = &[
    "ext4", "ext3", "ext2", "xfs", "btrfs", "ntfs", "ntfs3", "exfat", "vfat",
];

/// Usuario que pidió la acción (pkexec fija PKEXEC_UID).
pub(super) fn invoking_user() -> Option<(String, u32, u32)> {
    let uid: u32 = std::env::var("PKEXEC_UID").ok()?.parse().ok()?;
    fs::read_to_string("/etc/passwd")
        .ok()?
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 3 && f[2] == uid.to_string())
                .then(|| (f[0].to_owned(), uid, f[3].parse().unwrap_or(uid)))
        })
        .filter(|(name, uid, _)| *uid >= 1000 && is_human_user(name))
}

pub(super) fn blkid_value(uuid: &str, tag: &str) -> String {
    process::run("blkid", &["-U", uuid], MIN)
        .output
        .lines()
        .next()
        .map(|dev| {
            process::run("blkid", &["-o", "value", "-s", tag, dev.trim()], MIN)
                .output
                .trim()
                .to_owned()
        })
        .unwrap_or_default()
}

/// Nombre de carpeta seguro a partir de la etiqueta del disco.
pub(super) fn mount_dir_name(label: &str, uuid: &str) -> String {
    let clean: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.trim_matches('_').is_empty() {
        uuid.chars().take(8).collect()
    } else {
        clean
    }
}

pub(super) fn fstab_add(uuid: &str) -> (bool, String, String, Option<u64>) {
    let fail = |msg: String| (false, msg, String::new(), Some(0));
    let Some((user, uid, gid)) = invoking_user() else {
        return fail("No se pudo identificar al usuario".into());
    };
    let fstype = blkid_value(uuid, "TYPE");
    if !AUTOMOUNT_FS.contains(&fstype.as_str()) {
        return fail(format!(
            "Sistema de archivos no admitido para montar al iniciar: {fstype:?}"
        ));
    }
    let current = fs::read_to_string(FSTAB).unwrap_or_default();
    if current
        .lines()
        .any(|l| l.split_whitespace().next() == Some(&format!("UUID={uuid}")))
    {
        return fail("Esa partición ya está en /etc/fstab".into());
    }
    // Nunca particiones del sistema
    let dev = process::run("blkid", &["-U", uuid], MIN)
        .output
        .trim()
        .to_owned();
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    if mounts.lines().any(|l| {
        let mut f = l.split_whitespace();
        f.next() == Some(dev.as_str())
            && matches!(
                f.next(),
                Some("/" | "/boot" | "/boot/efi" | "/home" | "/usr" | "/var")
            )
    }) {
        return fail("Es una partición del sistema: no se toca".into());
    }
    let label = blkid_value(uuid, "LABEL");
    fstab_write(
        &format!("UUID={uuid}"),
        &user,
        uid,
        gid,
        &fstype,
        &label,
        uuid,
        &current,
        &mounts,
    )
}

/// Añade la línea a /etc/fstab (con copia), la verifica y monta; si algo falla
/// deja /etc/fstab como estaba.
#[allow(clippy::too_many_arguments)]
pub(super) fn fstab_write(
    spec: &str,
    user: &str,
    uid: u32,
    gid: u32,
    fstype: &str,
    label: &str,
    fallback_name: &str,
    current: &str,
    mounts: &str,
) -> (bool, String, String, Option<u64>) {
    let fail = |msg: String| (false, msg, String::new(), Some(0));
    let dir = format!("/media/{user}/{}", mount_dir_name(label, fallback_name));
    let (opts, pass) = match fstype {
        "ntfs" | "ntfs3" | "exfat" | "vfat" => (
            format!(
                "defaults,nofail,x-systemd.device-timeout=10s,x-gvfs-show,uid={uid},gid={gid},umask=022"
            ),
            0,
        ),
        // ext2/3/4: ante un error del sistema de archivos pasa a solo lectura
        // en vez de seguir escribiendo (protege discos con sectores dañados).
        _ => (
            "defaults,nofail,x-systemd.device-timeout=10s,x-gvfs-show,errors=remount-ro".to_owned(),
            2,
        ),
    };
    let line = format!("{spec} {dir} {fstype} {opts} 0 {pass} {FSTAB_MARK} {label}\n");
    if fs::copy(FSTAB, "/etc/fstab.admin-tasks.bak").is_err() {
        return fail("No se pudo hacer la copia de seguridad de /etc/fstab".into());
    }
    let mut updated = current.to_owned();
    if !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(&line);
    if fs::create_dir_all(&dir).is_err() || fs::write(FSTAB, &updated).is_err() {
        let _ = fs::write(FSTAB, current);
        return fail("No se pudo escribir /etc/fstab".into());
    }
    let _ = process::run("systemctl", &["daemon-reload"], MIN);
    // Comprobación: la nueva entrada debe ser válida (si ya estaba montado ahí, también vale)
    let verify = process::run(
        "findmnt",
        &["--verify", "--tab-file", FSTAB, "--target", &dir],
        MIN,
    );
    let already = mounts
        .lines()
        .any(|l| l.split_whitespace().nth(1) == Some(dir.as_str()));
    let mounted = already || process::run("mount", &[&dir], MIN).success;
    if !mounted {
        let _ = fs::write(FSTAB, current);
        let _ = process::run("systemctl", &["daemon-reload"], MIN);
        return (
            false,
            "No se pudo montar: /etc/fstab restaurado sin cambios".into(),
            verify.output,
            Some(0),
        );
    }
    (
        true,
        format!(
            "{} montada y se montará al iniciar en {dir}",
            if label.is_empty() {
                fallback_name
            } else {
                label
            }
        ),
        line,
        None,
    )
}

/// Valor de un campo de `dumpe2fs -h` («Filesystem UUID:   …»).
pub(super) fn dumpe2fs_field<'a>(out: &'a str, key: &str) -> &'a str {
    out.lines()
        .find_map(|l| l.strip_prefix(key))
        .map(|v| v.trim_start_matches(':').trim())
        .unwrap_or("")
}

/// Identifica el sistema de archivos como root: primero libblkid y, si falla
/// (sectores ilegibles donde busca firmas), el superbloque ext con dumpe2fs.
pub(super) fn probe_fs(dev: &str) -> Option<(String, String, String)> {
    let b = process::run("blkid", &["-p", "-o", "export", dev], MIN);
    let field = |k: &str| {
        b.output
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{k}=")))
            .unwrap_or("")
            .to_owned()
    };
    let t = field("TYPE");
    if !t.is_empty() {
        return Some((t, field("UUID"), field("LABEL")));
    }
    let d = process::run("dumpe2fs", &["-h", dev], MIN);
    let uuid = dumpe2fs_field(&d.output, "Filesystem UUID").to_owned();
    if uuid.is_empty() || !is_fs_uuid(&uuid) {
        return None;
    }
    let features = dumpe2fs_field(&d.output, "Filesystem features");
    let fstype = if features.contains("extent") || features.contains("flex_bg") {
        "ext4"
    } else if features.contains("has_journal") {
        "ext3"
    } else {
        "ext2"
    };
    let label = dumpe2fs_field(&d.output, "Filesystem volume name");
    let label = if label == "<none>" { "" } else { label };
    Some((fstype.to_owned(), uuid, label.to_owned()))
}

/// Ruta estable por número de serie que apunta a la partición.
pub(super) fn by_id_path(dev: &str) -> Option<String> {
    let target = fs::canonicalize(dev).ok()?;
    let mut names: Vec<String> = fs::read_dir("/dev/disk/by-id")
        .ok()?
        .flatten()
        .filter(|e| fs::canonicalize(e.path()).ok().as_ref() == Some(&target))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with("wwn-") && !n.starts_with("dm-"))
        .collect();
    names.sort();
    names
        .into_iter()
        .next()
        .map(|n| format!("/dev/disk/by-id/{n}"))
}

pub(super) fn fstab_add_dev(part: &str) -> (bool, String, String, Option<u64>) {
    let fail = |msg: String| (false, msg, String::new(), Some(0));
    let Some((user, uid, gid)) = invoking_user() else {
        return fail("No se pudo identificar al usuario".into());
    };
    let dev = format!("/dev/{part}");
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    if mounts
        .lines()
        .any(|l| l.split_whitespace().next() == Some(dev.as_str()))
    {
        return fail("La partición ya está montada".into());
    }
    let Some((fstype, uuid, label)) = probe_fs(&dev) else {
        return fail("No se pudo identificar el sistema de archivos (solo se admite ext2/3/4 si udev no lo detecta)".into());
    };
    if !AUTOMOUNT_FS.contains(&fstype.as_str()) {
        return fail(format!("Sistema de archivos no admitido: {fstype}"));
    }
    // Si udev sí lo conoce por UUID, se usa el UUID; si no, la ruta por número de serie.
    let spec = if Path::new("/dev/disk/by-uuid").join(&uuid).exists() {
        format!("UUID={uuid}")
    } else {
        match by_id_path(&dev) {
            Some(p) => p,
            None => {
                return fail("La partición no tiene una ruta estable en /dev/disk/by-id".into());
            }
        }
    };
    let current = fs::read_to_string(FSTAB).unwrap_or_default();
    if current.lines().any(|l| {
        let first = l.split_whitespace().next().unwrap_or("");
        first == spec || first == format!("UUID={uuid}")
    }) {
        return fail("Esa partición ya está en /etc/fstab".into());
    }
    fstab_write(
        &spec, &user, uid, gid, &fstype, &label, &uuid, &current, &mounts,
    )
}

/// Cambia la etiqueta con la herramienta oficial de cada sistema de archivos.
pub(super) fn disk_label(part: &str, label: &str) -> (bool, String, String, Option<u64>) {
    let dev = format!("/dev/{part}");
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mountpoint = mounts.lines().find_map(|l| {
        let mut f = l.split_whitespace();
        (f.next() == Some(dev.as_str())).then(|| f.next().unwrap_or("").to_owned())
    });
    if mountpoint
        .as_deref()
        .is_some_and(|m| matches!(m, "/" | "/boot" | "/boot/efi" | "/home" | "/usr" | "/var"))
    {
        return (
            false,
            "Es una partición del sistema: no se toca".into(),
            String::new(),
            Some(0),
        );
    }
    let Some((fstype, _, old)) = probe_fs(&dev) else {
        return (
            false,
            "No se pudo identificar el sistema de archivos".into(),
            String::new(),
            Some(0),
        );
    };
    let fat_label = label.to_ascii_uppercase();
    let out = match fstype.as_str() {
        "ext2" | "ext3" | "ext4" => process::run("e2label", &[&dev, label], MIN),
        "vfat" if label.len() <= 11 => process::run("fatlabel", &[&dev, &fat_label], MIN),
        "exfat" if label.len() <= 15 => process::run("exfatlabel", &[&dev, label], MIN),
        "ntfs" | "ntfs3" => process::run("ntfslabel", &[&dev, label], MIN),
        "btrfs" => process::run(
            "btrfs",
            &[
                "filesystem",
                "label",
                mountpoint.as_deref().unwrap_or(&dev),
                label,
            ],
            MIN,
        ),
        "vfat" | "exfat" => {
            return (
                false,
                "Nombre demasiado largo para ese formato (FAT: 11, exFAT: 15)".into(),
                String::new(),
                Some(0),
            );
        }
        other => {
            return (
                false,
                format!("Cambiar el nombre no está disponible para {other}"),
                String::new(),
                Some(0),
            );
        }
    };
    // Que udev y el escritorio vean el nombre nuevo.
    let _ = process::run(
        "udevadm",
        &[
            "trigger",
            "--action=change",
            &format!("/sys/class/block/{part}"),
        ],
        MIN,
    );
    done(
        out,
        &format!(
            "{} ahora se llama {label}{}",
            if old.is_empty() { part } else { &old },
            if mountpoint.is_some() {
                " (la carpeta donde se monta cambia al volver a montarla)"
            } else {
                ""
            }
        ),
    )
}

/// Quita la entrada de Admin Tasks de una partición (por UUID o por by-id).
pub(super) fn fstab_remove_dev(part: &str) -> (bool, String, String, Option<u64>) {
    let dev = format!("/dev/{part}");
    let target = fs::canonicalize(&dev).ok();
    let uuid = probe_fs(&dev).map(|(_, u, _)| u).unwrap_or_default();
    let current = fs::read_to_string(FSTAB).unwrap_or_default();
    let matches = |l: &str| {
        let first = l.split_whitespace().next().unwrap_or("");
        l.contains(FSTAB_MARK)
            && ((!uuid.is_empty() && first == format!("UUID={uuid}"))
                || (first.starts_with("/dev/disk/by-id/")
                    && target.is_some()
                    && fs::canonicalize(first).ok() == target))
    };
    let kept: Vec<&str> = current.lines().filter(|l| !matches(l)).collect();
    if kept.len() == current.lines().count() {
        return (
            false,
            "No hay una entrada de Admin Tasks para esa partición".into(),
            String::new(),
            Some(0),
        );
    }
    if fs::copy(FSTAB, "/etc/fstab.admin-tasks.bak").is_err() {
        return (
            false,
            "No se pudo hacer la copia de seguridad de /etc/fstab".into(),
            String::new(),
            Some(0),
        );
    }
    let mut text = kept.join("\n");
    text.push('\n');
    if fs::write(FSTAB, text).is_err() {
        return (
            false,
            "No se pudo escribir /etc/fstab".into(),
            String::new(),
            Some(0),
        );
    }
    let _ = process::run("systemctl", &["daemon-reload"], MIN);
    (
        true,
        "Ya no se montará al iniciar (sigue montada hasta reiniciar o desmontarla)".into(),
        String::new(),
        None,
    )
}

pub(super) fn fstab_remove(uuid: &str) -> (bool, String, String, Option<u64>) {
    let current = fs::read_to_string(FSTAB).unwrap_or_default();
    let key = format!("UUID={uuid}");
    // Solo se quitan entradas creadas por Admin Tasks (marcadas)
    let kept: Vec<&str> = current
        .lines()
        .filter(|l| !(l.split_whitespace().next() == Some(key.as_str()) && l.contains(FSTAB_MARK)))
        .collect();
    if kept.len() == current.lines().count() {
        return (
            false,
            "No hay una entrada de Admin Tasks para esa partición".into(),
            String::new(),
            Some(0),
        );
    }
    if fs::copy(FSTAB, "/etc/fstab.admin-tasks.bak").is_err() {
        return (
            false,
            "No se pudo hacer la copia de seguridad de /etc/fstab".into(),
            String::new(),
            Some(0),
        );
    }
    let mut text = kept.join("\n");
    text.push('\n');
    if fs::write(FSTAB, text).is_err() {
        return (
            false,
            "No se pudo escribir /etc/fstab".into(),
            String::new(),
            Some(0),
        );
    }
    let _ = process::run("systemctl", &["daemon-reload"], MIN);
    (
        true,
        "Ya no se montará al iniciar (sigue montada hasta reiniciar o desmontarla)".into(),
        String::new(),
        None,
    )
}

#[cfg(test)]
mod fstab_dev_tests {
    use super::*;

    #[test]
    fn reads_dumpe2fs_fields() {
        let out = "dumpe2fs 1.47.0 (5-Feb-2023)\nFilesystem volume name:   Datos\nFilesystem UUID:          0b7f6c1e-1111-4222-8333-944455556666\nFilesystem features:      has_journal ext_attr resize_inode dir_index filetype extent flex_bg\n";
        assert_eq!(dumpe2fs_field(out, "Filesystem volume name"), "Datos");
        assert_eq!(
            dumpe2fs_field(out, "Filesystem UUID"),
            "0b7f6c1e-1111-4222-8333-944455556666"
        );
        assert!(dumpe2fs_field(out, "Filesystem features").contains("extent"));
        assert_eq!(dumpe2fs_field(out, "Nope"), "");
    }
}
