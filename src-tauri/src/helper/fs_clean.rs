//! Borrado seguro de archivos antiguos (usado como root y como usuario).
//!
//! - No sigue enlaces simbólicos (los enlaces se borran como enlaces).
//! - No cruza a otros sistemas de archivos (equivalente a `find -xdev`).
//! - Respeta exclusiones (sockets X11, directorios privados de systemd…).
//! - Nunca borra la raíz indicada, solo su contenido.

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
use std::time::{Duration, SystemTime};

use walkdir::WalkDir;

#[derive(Debug, Default, Clone, Copy)]
pub struct CleanStats {
    pub files: u64,
    pub bytes: u64,
}

/// Borra archivos con antigüedad mayor que `min_age` dentro de `root`.
/// `excluded` son prefijos de nombre en el primer nivel (p. ej. ".X11-unix").
pub fn delete_older_than(
    root: &Path,
    min_age: Option<Duration>,
    excluded: &[&str],
    dry_run: bool,
) -> CleanStats {
    let mut stats = CleanStats::default();
    let Ok(root_meta) = fs::symlink_metadata(root) else {
        return stats;
    };
    if !root_meta.is_dir() {
        return stats;
    }
    let device = root_meta.dev();
    let now = SystemTime::now();

    // Nota: no se usa `contents_first` porque en walkdir invierte el efecto de
    // `filter_entry` (entraría en los directorios excluidos). Se recorre en
    // preorden y los directorios se eliminan al final, del más profundo al más alto.
    let walker = WalkDir::new(root)
        .min_depth(1)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let top_level_excluded = e.depth() == 1
                && e.file_name()
                    .to_str()
                    .is_some_and(|n| excluded.iter().any(|x| n.starts_with(x)));
            let same_fs = e.metadata().map(|m| m.dev() == device).unwrap_or(false);
            !top_level_excluded && same_fs
        });

    let mut dirs = Vec::new();
    for entry in walker.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let ft = meta.file_type();
        if ft.is_socket() || ft.is_fifo() || ft.is_block_device() || ft.is_char_device() {
            continue;
        }
        if ft.is_dir() {
            if is_old(&meta, now, min_age) {
                dirs.push(entry.into_path());
            }
            continue;
        }
        if !is_old(&meta, now, min_age) {
            continue;
        }
        if dry_run || fs::remove_file(entry.path()).is_ok() {
            stats.files += 1;
            stats.bytes += meta.len();
        }
    }
    if !dry_run {
        // Solo se borran si han quedado vacíos (remove_dir falla en otro caso).
        for dir in dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
    stats
}

fn is_old(meta: &fs::Metadata, now: SystemTime, min_age: Option<Duration>) -> bool {
    let Some(age) = min_age else { return true };
    meta.modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .is_some_and(|d| d >= age)
}

/// Log rotado: `syslog.1`, `auth.log.2.gz`, `kern.log.old`…
pub fn is_rotated_log(name: &str) -> bool {
    name.ends_with(".gz")
        || name.ends_with(".xz")
        || name.ends_with(".old")
        || name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| !ext.is_empty() && ext.chars().all(|c| c.is_ascii_digit()))
}

pub const DAY: Duration = Duration::from_secs(86_400);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_only_inside_root_and_respects_exclusions() {
        let base = std::env::temp_dir().join(format!("admin-tasks-test-{}", std::process::id()));
        let root = base.join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(root.join(".X11-unix")).unwrap();
        fs::write(root.join("a.txt"), b"hola").unwrap();
        fs::write(root.join("sub/b.txt"), b"mundo!").unwrap();
        fs::write(root.join(".X11-unix/X0"), b"x").unwrap();
        let outside = base.join("fuera.txt");
        fs::write(&outside, b"no tocar").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("enlace")).unwrap();

        let dry = delete_older_than(&root, None, &[".X11-unix"], true);
        assert_eq!(dry.files, 3); // a.txt, sub/b.txt y el enlace (como enlace)
        assert!(root.join("a.txt").exists());

        let real = delete_older_than(&root, None, &[".X11-unix"], false);
        assert_eq!(real.files, 3);
        assert!(root.exists(), "la raíz nunca se borra");
        assert!(root.join(".X11-unix/X0").exists(), "exclusión respetada");
        assert!(outside.exists(), "no se siguen enlaces simbólicos");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rotated_log_names() {
        for n in ["syslog.1", "auth.log.2.gz", "kern.log.old", "dpkg.log.10"] {
            assert!(is_rotated_log(n), "{n}");
        }
        for n in ["syslog", "auth.log", "Xorg.0.log", "cloud-init.log"] {
            assert!(!is_rotated_log(n), "{n}");
        }
    }

    #[test]
    fn age_filter() {
        let base = std::env::temp_dir().join(format!("admin-tasks-age-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("nuevo"), b"1").unwrap();
        let stats = delete_older_than(&base, Some(DAY), &[], false);
        assert_eq!(stats.files, 0);
        assert!(base.join("nuevo").exists());
        fs::remove_dir_all(&base).unwrap();
    }
}
