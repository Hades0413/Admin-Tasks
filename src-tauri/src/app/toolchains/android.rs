//! Android SDK: NDK, build-tools, plataformas, imágenes de sistema y emuladores.
//! Todo vive en tu carpeta personal, así que se gestiona sin privilegios.

use std::fs;
use std::path::{Path, PathBuf};

use super::common::{dir_size, file_name, home, remove_version_dir, subdirs};
use super::{ToolAction, Toolchain, ToolchainInfo, VersionInfo, ok, unsupported};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

pub struct Android;

/// Componentes con versiones que se pueden borrar: (carpeta, etiqueta, profundidad).
const COMPONENTS: &[(&str, &str, usize)] = &[
    ("ndk", "NDK", 1),
    ("build-tools", "Build-tools", 1),
    ("platforms", "Plataforma", 1),
    ("sources", "Código fuente", 1),
    ("cmake", "CMake", 1),
    ("system-images", "Imagen de sistema", 3),
];

/// Archivos de datos de un emulador que se regeneran al arrancar en frío.
const WIPE_FILES: &[&str] = &[
    "userdata-qemu.img",
    "userdata-qemu.img.qcow2",
    "cache.img",
    "cache.img.qcow2",
    "snapshots",
    "encryptionkey.img",
    "encryptionkey.img.qcow2",
    "multiinstance.lock",
];

pub fn sdk_root() -> Option<PathBuf> {
    ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain([home().join("Android/Sdk")])
        .find(|p| p.join("platform-tools").is_dir() || p.join("build-tools").is_dir())
}

fn avd_root() -> PathBuf {
    std::env::var_os("ANDROID_AVD_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".android/avd"))
}

/// Ordena versiones tipo "36.1.0", "android-36.1", "28.2.13676358".
fn version_key(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect()
}

fn component_dirs(sdk: &Path, folder: &str, depth: usize) -> Vec<PathBuf> {
    let mut level = vec![sdk.join(folder)];
    for _ in 0..depth {
        level = level.iter().flat_map(|d| subdirs(d)).collect();
    }
    level
}

/// Un emulador está en uso si su proceso de QEMU tiene el nombre del AVD en la línea de comandos.
fn avd_running(name: &str) -> bool {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            fs::read(e.path().join("cmdline")).is_ok_and(|c| {
                let cmd = String::from_utf8_lossy(&c);
                let args: Vec<&str> = cmd.split('\0').collect();
                args.first()
                    .is_some_and(|a| a.contains("qemu-system") || a.ends_with("emulator"))
                    && args
                        .windows(2)
                        .any(|w| (w[0] == "-avd" && w[1] == name) || w[0] == format!("@{name}"))
                    || args.contains(&format!("@{name}").as_str())
            })
        })
}

fn avds() -> Vec<(String, PathBuf)> {
    subdirs(&avd_root())
        .into_iter()
        .filter_map(|d| {
            file_name(&d)
                .strip_suffix(".avd")
                .map(|n| (n.to_owned(), d.clone()))
        })
        .collect()
}

fn wipe_size(dir: &Path) -> u64 {
    WIPE_FILES
        .iter()
        .map(|f| dir.join(f))
        .map(|p| {
            if p.is_dir() {
                dir_size(&p)
            } else {
                fs::metadata(&p).map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

impl Toolchain for Android {
    fn detect(&self) -> Option<ToolchainInfo> {
        let sdk = sdk_root()?;
        let mut versions = Vec::new();

        for (folder, label, depth) in COMPONENTS {
            let mut dirs = component_dirs(&sdk, folder, *depth);
            dirs.sort_by_key(|d| {
                std::cmp::Reverse(version_key(
                    &d.strip_prefix(sdk.join(folder))
                        .unwrap_or(d)
                        .display()
                        .to_string(),
                ))
            });
            let several = dirs.len() > 1;
            for (i, d) in dirs.iter().enumerate() {
                let rel = d
                    .strip_prefix(sdk.join(folder))
                    .unwrap_or(d)
                    .display()
                    .to_string();
                versions.push(VersionInfo {
                    id: d.display().to_string(),
                    label: format!("{label} {rel}"),
                    version: rel.clone(),
                    path: d.display().to_string(),
                    size_bytes: Some(dir_size(d)),
                    // La más reciente de cada componente se marca como «actual».
                    is_current: i == 0 && several,
                    extra: vec![(*label).to_owned()],
                    removable: true,
                    ..Default::default()
                });
            }
        }

        for (name, dir) in avds() {
            let running = avd_running(&name);
            let reclaim = wipe_size(&dir);
            let config = fs::read_to_string(dir.join("config.ini")).unwrap_or_default();
            let image = config
                .lines()
                .find_map(|l| l.strip_prefix("image.sysdir.1="))
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_owned();
            let mut extra = vec!["Emulador".to_owned()];
            if !image.is_empty() {
                extra.push(image);
            }
            if reclaim > 0 {
                extra.push(format!(
                    "«Borrar datos» libera {:.1} GB",
                    reclaim as f64 / 1e9
                ));
            }
            if running {
                extra.push("En ejecución".into());
            }
            versions.push(VersionInfo {
                id: format!("avd:{name}"),
                label: format!("Emulador {name}"),
                version: name.clone(),
                path: dir.display().to_string(),
                size_bytes: Some(dir_size(&dir)),
                is_current: running,
                extra,
                removable: !running,
                can_wipe: !running && reclaim > 0,
                outdated: false,
                ..Default::default()
            });
        }

        Some(ToolchainInfo {
            id: "android",
            name: "Android SDK",
            manager: sdk.display().to_string(),
            versions,
            notes: vec![
                "Marcada como «Activa» = la versión más reciente de cada componente. Antes de borrar NDK o build-tools antiguos, comprueba que ningún proyecto los fije en build.gradle (ndkVersion, buildToolsVersion).".into(),
                "«Borrar datos» de un emulador equivale a «Wipe Data» de Android Studio: vuelve al estado de fábrica.".into(),
            ],
            ..Default::default()
        })
    }
}

pub async fn perform(action: ToolAction, target: &str) -> AppResult<TaskReport> {
    let sdk = sdk_root().ok_or_else(|| AppError::NotFound("Android SDK".into()))?;
    if let Some(name) = target.strip_prefix("avd:") {
        let (_, dir) = avds()
            .into_iter()
            .find(|(n, _)| n == name)
            .ok_or_else(|| AppError::NotFound(format!("emulador {name}")))?;
        if avd_running(name) {
            return Err(AppError::InvalidInput("cierra el emulador antes".into()));
        }
        return match action {
            ToolAction::Wipe => {
                let before = wipe_size(&dir);
                for f in WIPE_FILES {
                    let p = dir.join(f);
                    let _ = if p.is_dir() {
                        fs::remove_dir_all(&p)
                    } else {
                        fs::remove_file(&p)
                    };
                }
                let mut r = ok(
                    "android",
                    format!("Datos de {name} borrados: arrancará como recién creado"),
                );
                r.freed_bytes = before.saturating_sub(wipe_size(&dir));
                Ok(r)
            }
            ToolAction::Uninstall => {
                let freed = remove_version_dir(&dir, &avd_root())?;
                let _ = fs::remove_file(avd_root().join(format!("{name}.ini")));
                let mut r = ok("android", format!("Emulador {name} eliminado"));
                r.freed_bytes = freed;
                Ok(r)
            }
            a => Err(unsupported("android", a)),
        };
    }
    if action != ToolAction::Uninstall {
        return Err(unsupported("android", action));
    }
    // El objetivo debe ser un componente detectado dentro de su carpeta del SDK.
    let path = PathBuf::from(target);
    let (folder, ..) = COMPONENTS
        .iter()
        .find(|(folder, _, depth)| component_dirs(&sdk, folder, *depth).contains(&path))
        .ok_or_else(|| AppError::InvalidInput("componente del SDK no reconocido".into()))?;
    let freed = remove_version_dir(&path, &sdk.join(folder))?;
    // Limpia carpetas intermedias vacías (system-images/android-35/google_apis…).
    let mut parent = path.parent();
    while let Some(p) = parent.filter(|p| *p != sdk.join(folder) && p.starts_with(sdk.join(folder)))
    {
        if fs::remove_dir(p).is_err() {
            break;
        }
        parent = p.parent();
    }
    let mut r = ok("android", format!("{} eliminado", file_name(&path)));
    r.freed_bytes = freed;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::version_key;

    #[test]
    fn ordering() {
        let mut v = vec!["28.0.3", "36.1.0", "34.0.0"];
        v.sort_by_key(|x| std::cmp::Reverse(version_key(x)));
        assert_eq!(v, ["36.1.0", "34.0.0", "28.0.3"]);
        assert!(version_key("android-36.1") > version_key("android-36"));
    }
}
