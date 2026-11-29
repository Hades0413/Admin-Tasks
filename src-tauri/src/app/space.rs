//! Analizador de espacio: qué ocupa tu carpeta personal, los grandes
//! consumidores conocidos (Docker, Flatpak, Steam, SDKs, máquinas virtuales…)
//! y los archivos más grandes. Solo mide: la limpieza está en Mantenimiento.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::app::toolchains::dir_size_of;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SizedEntry {
    pub label: String,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceReport {
    /// Carpetas y archivos de primer nivel de tu carpeta personal (de mayor a menor).
    pub home: Vec<SizedEntry>,
    /// Consumidores conocidos que existen en este equipo.
    pub known: Vec<SizedEntry>,
    /// Juegos instalados en Steam.
    pub games: Vec<SizedEntry>,
    /// Archivos de más de 500 MB en tu carpeta personal.
    pub big_files: Vec<SizedEntry>,
}

const BIG_FILE: u64 = 500 * 1024 * 1024;

fn known_paths(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let h = |p: &str| home.join(p);
    vec![
        (
            "Docker (rootless): imágenes y volúmenes",
            h(".local/share/docker"),
        ),
        (
            "Flatpak del sistema (apps y runtimes)",
            PathBuf::from("/var/lib/flatpak"),
        ),
        ("Flatpak de usuario", h(".local/share/flatpak")),
        ("Datos de apps Flatpak (Steam, Discord…)", h(".var/app")),
        ("Snaps", PathBuf::from("/var/lib/snapd/snaps")),
        ("mise: lenguajes instalados", h(".local/share/mise")),
        ("Rust: toolchains (rustup)", h(".rustup")),
        (
            "Rust: dependencias descargadas (cargo)",
            h(".cargo/registry"),
        ),
        ("IDEs de JetBrains", h(".local/share/JetBrains")),
        ("Caché de JetBrains", h(".cache/JetBrains")),
        ("Android SDK", h("Android/Sdk")),
        ("Emuladores de Android", h(".android/avd")),
        ("Máquinas virtuales (VirtualBox)", h("VirtualBox VMs")),
        ("Gradle", h(".gradle")),
        ("Maven", h(".m2")),
        ("Papelera", h(".local/share/Trash")),
        ("Caché de usuario", h(".cache")),
    ]
}

fn sized(label: impl Into<String>, path: &Path) -> SizedEntry {
    SizedEntry {
        label: label.into(),
        path: path.display().to_string(),
        size_bytes: dir_size_of(path),
    }
}

fn file_size(path: &Path) -> u64 {
    fs::symlink_metadata(path)
        .map(|m| if m.is_file() { m.len() } else { 0 })
        .unwrap_or(0)
}

/// Archivos grandes sin cruzar a otros discos ni seguir enlaces.
fn big_files(root: &Path) -> Vec<SizedEntry> {
    let Ok(dev) = fs::metadata(root).map(|m| m.dev()) else {
        return Vec::new();
    };
    let mut found: Vec<SizedEntry> = walkdir::WalkDir::new(root)
        .follow_links(false)
        .same_file_system(true)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            (m.len() >= BIG_FILE && m.dev() == dev).then(|| SizedEntry {
                label: e.file_name().to_string_lossy().into_owned(),
                path: e.path().display().to_string(),
                size_bytes: m.len(),
            })
        })
        .collect();
    found.sort_by_key(|e| std::cmp::Reverse(e.size_bytes));
    found.truncate(20);
    found
}

pub fn report() -> SpaceReport {
    let home = dirs::home_dir().unwrap_or_default();
    let mut top: Vec<SizedEntry> = fs::read_dir(&home)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            let path = e.path();
            let size = if ft.is_dir() {
                dir_size_of(&path)
            } else if ft.is_file() {
                file_size(&path)
            } else {
                0
            };
            (size > 0).then(|| SizedEntry {
                label: e.file_name().to_string_lossy().into_owned(),
                path: path.display().to_string(),
                size_bytes: size,
            })
        })
        .collect();
    top.sort_by_key(|e| std::cmp::Reverse(e.size_bytes));
    top.truncate(25);

    let mut known: Vec<SizedEntry> = known_paths(&home)
        .into_iter()
        .filter(|(_, p)| p.is_dir())
        .map(|(label, p)| sized(label, &p))
        .filter(|e| e.size_bytes > 0)
        .collect();
    known.sort_by_key(|e| std::cmp::Reverse(e.size_bytes));

    let mut games: Vec<SizedEntry> = [
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common"),
        home.join(".local/share/Steam/steamapps/common"),
        home.join(".steam/steam/steamapps/common"),
    ]
    .iter()
    .filter(|d| d.is_dir())
    .flat_map(|d| {
        fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
    })
    .filter(|p| p.is_dir())
    .map(|p| {
        sized(
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            &p,
        )
    })
    .filter(|e| e.size_bytes > 0)
    .collect();
    games.sort_by_key(|e| std::cmp::Reverse(e.size_bytes));
    games.dedup_by(|a, b| a.path == b.path);

    SpaceReport {
        home: top,
        known,
        games,
        big_files: big_files(&home),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_big_files() {
        let d = std::env::temp_dir().join(format!("at-space-{}", std::process::id()));
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("pequeño.txt"), "x").unwrap();
        // Archivo disperso: ocupa 600 MB de tamaño lógico sin gastar disco
        let f = fs::File::create(d.join("sub/grande.iso")).unwrap();
        f.set_len(600 * 1024 * 1024).unwrap();
        let big = big_files(&d);
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].label, "grande.iso");
        fs::remove_dir_all(&d).unwrap();
    }
}
