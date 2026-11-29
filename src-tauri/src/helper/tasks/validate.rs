//! Validación de los argumentos de las tareas (lista cerrada: todo lo que no
//! encaje aquí se rechaza antes de ejecutar nada).

use super::*;

/// Nombre de instantánea de Timeshift: `AAAA-MM-DD_HH-MM-SS`.
pub(super) fn is_snapshot_name(n: &str) -> bool {
    n.len() == 19
        && n.char_indices().all(|(i, c)| match i {
            4 | 7 | 13 | 16 => c == '-',
            10 => c == '_',
            _ => c.is_ascii_digit(),
        })
}

pub(super) fn is_package_name(p: &str) -> bool {
    p.len() >= 2
        && p.len() <= 100
        && p.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && p.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c))
}

pub(super) fn is_snap_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && !n.starts_with('-')
        && n.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub(super) fn is_flatpak_id(i: &str) -> bool {
    i.len() <= 255
        && i.matches('.').count() >= 2
        && !i.starts_with(['.', '-'])
        && i.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Nombre simple de archivo o carpeta (sin rutas).
pub(super) fn is_plain_file_name(f: &str) -> bool {
    !f.is_empty()
        && f.len() <= 200
        && !f.starts_with(['.', '-'])
        && f.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+@".contains(c))
}

pub(super) const MANAGEABLE_GROUPS: &[&str] = &[
    "sudo",
    "docker",
    "lxd",
    "disk",
    "libvirt",
    "adm",
    "kvm",
    "vboxusers",
    "lpadmin",
    "dialout",
    "plugdev",
    "sambashare",
];

/// Ruta absoluta a un .deb dentro de /home (sin «..», sin enlaces simbólicos).
pub(super) fn is_user_deb_path(p: &str) -> bool {
    let path = Path::new(p);
    p.starts_with("/home/")
        && p.ends_with(".deb")
        && p.len() <= 512
        && !p.contains("/../")
        && !p.contains('\n')
        && fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// UUID de sistema de archivos: hexadecimal y guiones (ext4: 36 caracteres, vfat: XXXX-XXXX).
pub(super) fn is_fs_uuid(u: &str) -> bool {
    (8..=36).contains(&u.len())
        && u.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        && !u.starts_with('-')
}

/// Partición existente (`sda1`, `nvme0n1p2`…), no un disco entero.
pub(super) fn is_partition_name(p: &str) -> bool {
    let ok_chars = !p.is_empty()
        && p.len() <= 20
        && p.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    ok_chars
        && ["sd", "nvme", "vd", "hd", "mmcblk"]
            .iter()
            .any(|x| p.starts_with(x))
        && Path::new("/sys/class/block")
            .join(p)
            .join("partition")
            .exists()
}

/// Nombre de disco: letras, números, `-` y `_` (1–16; sin espacios ni rutas).
pub(super) fn is_disk_label(l: &str) -> bool {
    (1..=16).contains(&l.len())
        && !l.starts_with('-')
        && l.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Usuario humano existente (UID 1000-59999) con nombre válido.
pub(super) fn is_human_user(u: &str) -> bool {
    let valid = !u.is_empty()
        && u.len() <= 32
        && u.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && !u.starts_with('-');
    valid
        && fs::read_to_string("/etc/passwd").is_ok_and(|p| {
            p.lines().any(|l| {
                let f: Vec<&str> = l.split(':').collect();
                f.len() > 2
                    && f[0] == u
                    && f[2]
                        .parse::<u32>()
                        .is_ok_and(|uid| (1000..60000).contains(&uid))
            })
        })
}

pub(super) fn is_php_version(v: &str) -> bool {
    let mut p = v.split('.');
    matches!((p.next(), p.next(), p.next()), (Some(a), Some(b), None) if a.len() == 1 && (1..=2).contains(&b.len()) && a.chars().chain(b.chars()).all(|c| c.is_ascii_digit()))
}

pub(super) fn is_block_device_name(dev: &str) -> bool {
    let ok_chars = !dev.is_empty()
        && dev.len() <= 16
        && dev
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    ok_chars
        && ["sd", "nvme", "vd", "hd", "mmcblk"]
            .iter()
            .any(|p| dev.starts_with(p))
        && Path::new("/sys/block").join(dev).exists()
}
