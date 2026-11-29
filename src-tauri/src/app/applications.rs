//! Inventario de aplicaciones instaladas fuera de los repositorios: /opt y
//! AppImages. Son las que no se actualizan con `apt upgrade`, así que la app
//! indica de dónde vienen, su versión, su antigüedad y los restos que dejan.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

use crate::helper::fs_clean;

/// Carpetas de /opt que se gestionan en otras pestañas o son internas.
const SKIP: &[&str] = &["containerd", "java", "maven", "flutter"];
/// Las que se actualizan solas desde la propia aplicación.
const SELF_UPDATING: &[&str] = &[
    "android-studio",
    "pycharm",
    "Postman",
    "BurpSuite",
    "Devin",
    "idea",
    "webstorm",
    "clion",
    "goland",
    "rider",
    "datagrip",
    "phpstorm",
    "rustrover",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// Identificador para acciones: "apt:pkg", "snap:x", "flatpak:id", "opt:dir", "appimage:/ruta".
    pub id: String,
    pub name: String,
    pub path: String,
    pub version: Option<String>,
    /// "apt" (repositorio), "deb" (.deb descargado), "self" (se actualiza sola), "manual", "appimage".
    pub origin: &'static str,
    pub package: Option<String>,
    pub owned_by_user: bool,
    pub size_bytes: u64,
    pub updated_epoch: u64,
    pub leftovers_bytes: u64,
    pub has_launcher: bool,
    pub advice: String,
    /// No se puede desinstalar desde aquí (componente esencial del sistema).
    pub protected: bool,
}

fn epoch(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn json_field(path: &Path, field: &str) -> Option<String> {
    let v: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    v.get(field)?.as_str().map(str::to_owned)
}

/// Paquete de dpkg que instaló una ruta (busca en /var/lib/dpkg/info/*.list).
fn dpkg_owners() -> HashMap<String, String> {
    let mut map = HashMap::new();
    for e in fs::read_dir("/var/lib/dpkg/info")
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pkg) = name.strip_suffix(".list") else {
            continue;
        };
        let Ok(content) = fs::read_to_string(e.path()) else {
            continue;
        };
        for line in content
            .lines()
            .filter(|l| l.starts_with("/opt/") && l.matches('/').count() == 2)
        {
            map.insert(
                line.to_owned(),
                pkg.split(':').next().unwrap_or(pkg).to_owned(),
            );
        }
    }
    map
}

/// Escritorio (.desktop) de /usr/share/applications → paquete que lo instaló.
pub(crate) fn desktop_owners() -> HashMap<PathBuf, String> {
    let mut map = HashMap::new();
    for e in fs::read_dir("/var/lib/dpkg/info")
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pkg) = name.strip_suffix(".list") else {
            continue;
        };
        let Ok(content) = fs::read_to_string(e.path()) else {
            continue;
        };
        for line in content
            .lines()
            .filter(|l| l.starts_with("/usr/share/applications/") && l.ends_with(".desktop"))
        {
            map.insert(
                PathBuf::from(line),
                pkg.split(':').next().unwrap_or(pkg).to_owned(),
            );
        }
    }
    map
}

/// Claves de un archivo .desktop (sección principal).
pub(crate) fn desktop_entry(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut main = false;
    for line in fs::read_to_string(path).unwrap_or_default().lines() {
        let l = line.trim();
        if l.starts_with('[') {
            main = l == "[Desktop Entry]";
        } else if main
            && let Some((k, v)) = l.split_once('=') {
                map.entry(k.to_owned()).or_insert_with(|| v.to_owned());
            }
    }
    map
}

fn installed_size_kb(pkg: &str) -> u64 {
    let status = fs::read_to_string("/var/lib/dpkg/status").unwrap_or_default();
    status
        .split("\n\n")
        .find(|b| b.lines().any(|l| l == format!("Package: {pkg}")))
        .and_then(|b| b.lines().find_map(|l| l.strip_prefix("Installed-Size: ")))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// Paquetes apt instalados a mano que tienen icono en el menú de aplicaciones.
fn apt_apps(_opt_owners: &HashMap<String, String>, now: u64) -> Vec<AppInfo> {
    let manual: std::collections::HashSet<String> = std::process::Command::new("apt-mark")
        .arg("showmanual")
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let versions = dpkg_versions();
    let mut by_pkg: HashMap<String, (String, bool)> = HashMap::new();
    for (desktop, pkg) in desktop_owners() {
        if !manual.contains(&pkg) {
            continue;
        }
        let e = desktop_entry(&desktop);
        if e.get("NoDisplay").is_some_and(|v| v == "true")
            || e.get("Type").is_some_and(|t| t != "Application")
        {
            continue;
        }
        let name = e.get("Name").cloned().unwrap_or_else(|| pkg.clone());
        by_pkg.entry(pkg).or_insert((name, true));
    }
    by_pkg
        .into_iter()
        .map(|(pkg, (name, launcher))| {
            let updated = fs::metadata(format!("/var/lib/dpkg/info/{pkg}.list"))
                .and_then(|m| m.modified())
                .map(epoch)
                .unwrap_or(0);
            let protected = crate::helper::PROTECTED_PACKAGES.contains(&pkg.as_str());
            let repo = in_repository(&pkg);
            let origin = if repo { "apt" } else { "deb" };
            AppInfo {
                id: format!("apt:{pkg}"),
                name,
                path: format!("paquete {pkg}"),
                version: versions.get(&pkg).cloned(),
                origin,
                package: Some(pkg.clone()),
                owned_by_user: false,
                size_bytes: installed_size_kb(&pkg) * 1024,
                updated_epoch: updated,
                leftovers_bytes: 0,
                has_launcher: launcher,
                advice: if protected {
                    "Componente esencial del escritorio: no se desinstala desde aquí.".into()
                } else {
                    advice(origin, now.saturating_sub(updated) / 86_400)
                },
                protected,
            }
        })
        .collect()
}

fn snap_apps(now: u64) -> Vec<AppInfo> {
    let out = std::process::Command::new("snap")
        .arg("list")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    out.lines()
        .skip(1)
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let (name, version, notes) = (
                *c.first()?,
                *c.get(1)?,
                c.last().copied().unwrap_or_default(),
            );
            let infra = ["base", "core", "snapd", "gadget", "kernel"]
                .iter()
                .any(|n| notes.contains(n))
                || [
                    "gnome-",
                    "gtk-common",
                    "mesa-",
                    "kf5-",
                    "kf6-",
                    "core",
                    "bare",
                    "snapd",
                ]
                .iter()
                .any(|p| name.starts_with(p));
            if infra {
                return None;
            }
            let files: Vec<_> = fs::read_dir("/var/lib/snapd/snaps")
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(&format!("{name}_"))
                })
                .collect();
            let size = files
                .iter()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum();
            let updated = files
                .iter()
                .filter_map(|e| e.metadata().ok()?.modified().ok())
                .map(epoch)
                .max()
                .unwrap_or(0);
            Some(AppInfo {
                id: format!("snap:{name}"),
                name: name.to_owned(),
                path: format!("/snap/{name}"),
                version: Some(version.to_owned()),
                origin: "snap",
                package: None,
                owned_by_user: false,
                size_bytes: size,
                updated_epoch: updated,
                leftovers_bytes: 0,
                has_launcher: true,
                advice: format!(
                    "Snap: se actualiza sola.{}",
                    if now.saturating_sub(updated) / 86_400 > 180 {
                        " Lleva más de 6 meses sin actualizarse: puede estar abandonada."
                    } else {
                        ""
                    }
                ),
                protected: matches!(
                    name,
                    "snapd" | "snap-store" | "firmware-updater" | "desktop-security-center"
                ),
            })
        })
        .collect()
}

fn flatpak_apps(_now: u64) -> Vec<AppInfo> {
    let out = std::process::Command::new("flatpak")
        .args([
            "list",
            "--app",
            "--columns=application,name,version,installation",
        ])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    out.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            let id = c.first()?.trim();
            if id.is_empty() {
                return None;
            }
            let user = c.get(3).is_some_and(|i| i.trim() == "user");
            let base = if user {
                dirs::data_dir()
                    .unwrap_or_default()
                    .join("flatpak/app")
                    .join(id)
            } else {
                PathBuf::from("/var/lib/flatpak/app").join(id)
            };
            Some(AppInfo {
                id: format!("flatpak:{id}"),
                name: c
                    .get(1)
                    .map(|n| n.trim().to_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| id.to_owned()),
                path: id.to_owned(),
                version: c
                    .get(2)
                    .map(|v| v.trim().to_owned())
                    .filter(|v| !v.is_empty()),
                origin: "flatpak",
                package: None,
                owned_by_user: user,
                size_bytes: fs_clean::delete_older_than(&base, None, &[], true).bytes,
                updated_epoch: fs::metadata(&base)
                    .and_then(|m| m.modified())
                    .map(epoch)
                    .unwrap_or(0),
                leftovers_bytes: 0,
                has_launcher: true,
                advice: format!(
                    "Flatpak ({}): se actualiza con «flatpak update».",
                    if user { "de usuario" } else { "del sistema" }
                ),
                protected: false,
            })
        })
        .collect()
}

fn dpkg_versions() -> HashMap<String, String> {
    let status = fs::read_to_string("/var/lib/dpkg/status").unwrap_or_default();
    status
        .split("\n\n")
        .filter_map(|b| {
            let pkg = b.lines().find_map(|l| l.strip_prefix("Package: "))?;
            let ver = b.lines().find_map(|l| l.strip_prefix("Version: "))?;
            Some((pkg.to_owned(), ver.to_owned()))
        })
        .collect()
}

/// ¿El paquete está disponible en algún repositorio configurado? (`apt-cache policy`).
fn in_repository(pkg: &str) -> bool {
    std::process::Command::new("apt-cache")
        .args(["policy", pkg])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout).lines().any(|l| {
                l.trim_start().starts_with(|c: char| c.is_ascii_digit())
                    && (l.contains("http") || l.contains("file:"))
            })
        })
        .unwrap_or(false)
}

fn launcher_execs() -> Vec<String> {
    let home = dirs::home_dir().unwrap_or_default();
    [
        PathBuf::from("/usr/share/applications"),
        home.join(".local/share/applications"),
    ]
    .iter()
    .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten())
    .filter_map(|e| fs::read_to_string(e.path()).ok())
    .flat_map(|c| {
        c.lines()
            .filter_map(|l| l.strip_prefix("Exec=").map(str::to_owned))
            .collect::<Vec<_>>()
    })
    .collect()
}

/// Momento en que el archivo llegó al disco. Los tarballs (JetBrains…) conservan
/// fechas de modificación antiguas o falsas; `ctime` refleja la extracción.
fn install_time(p: &Path) -> SystemTime {
    fs::metadata(p)
        .map(|m| {
            let ctime = UNIX_EPOCH + std::time::Duration::from_secs(u64::try_from(m.ctime()).unwrap_or(0));
            m.modified().map_or(ctime, |mt| mt.max(ctime))
        })
        .unwrap_or(UNIX_EPOCH)
}

fn detect_version(dir: &Path) -> Option<(String, SystemTime)> {
    let candidates: [(&str, &str); 5] = [
        ("product-info.json", "dataDirectoryName"),
        ("resources/app/package.json", "version"),
        ("app/resources/app/package.json", "version"),
        ("resources/app/product.json", "version"),
        ("version", ""),
    ];
    for (file, field) in candidates {
        let p = dir.join(file);
        if !p.is_file() {
            continue;
        }
        let v = if field.is_empty() {
            fs::read_to_string(&p).ok().map(|s| s.trim().to_owned())
        } else {
            json_field(&p, field)
        };
        if let Some(v) = v.filter(|v| !v.is_empty() && v.len() < 60) {
            return Some((v, install_time(&p)));
        }
    }
    let build = fs::read_to_string(dir.join("build.txt")).ok()?;
    Some((build.trim().to_owned(), install_time(&dir.join("build.txt"))))
}

fn leftovers(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.ends_with("-old")
                || n.ends_with(".old")
                || n.ends_with(".tar.gz")
                || n.ends_with(".zip")
                || n.ends_with(".bak")
        })
        .map(|e| {
            if e.path().is_dir() {
                fs_clean::delete_older_than(&e.path(), None, &[], true).bytes
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

fn advice(origin: &str, age_days: u64) -> String {
    let stale = age_days > 180;
    match origin {
        "apt" => "Se actualiza con el sistema (apt).".into(),
        "deb" => format!(
            "Paquete .deb descargado a mano: NO recibe actualizaciones. Descarga la versión nueva desde su web{}.",
            if stale {
                " (lleva más de 6 meses sin cambios)"
            } else {
                ""
            }
        ),
        "self" => format!(
            "Se actualiza desde la propia aplicación (Ayuda → Buscar actualizaciones){}.",
            if stale {
                "; lleva más de 6 meses sin actualizarse"
            } else {
                ""
            }
        ),
        "appimage" => format!(
            "AppImage: no se actualiza sola. Revisa su web{}.",
            if stale { " (más de 6 meses)" } else { "" }
        ),
        _ => format!(
            "Instalada a mano: actualízala desde su web{}.",
            if stale {
                " (más de 6 meses sin cambios)"
            } else {
                ""
            }
        ),
    }
}

pub fn list() -> Vec<AppInfo> {
    // SAFETY: getuid no tiene precondiciones.
    let uid = unsafe { libc::getuid() };
    let now = epoch(SystemTime::now());
    let owners = dpkg_owners();
    let versions = dpkg_versions();
    let execs = launcher_execs();
    let has_launcher = |p: &Path| {
        let s = p.display().to_string();
        execs.iter().any(|e| e.contains(&s))
    };

    let mut apps = Vec::new();
    for dir in fs::read_dir("/opt")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
    {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if SKIP.contains(&name.as_str()) {
            continue;
        }
        let meta = fs::metadata(&dir).ok();
        let owned = meta.as_ref().is_some_and(|m| m.uid() == uid);
        let package = owners.get(&dir.display().to_string()).cloned();
        let detected = detect_version(&dir);
        let version = package
            .as_ref()
            .and_then(|p| versions.get(p).cloned())
            .or_else(|| detected.as_ref().map(|(v, _)| v.clone()));
        let updated = detected
            .map(|(_, t)| epoch(t))
            .or_else(|| meta.and_then(|m| m.modified().ok()).map(epoch))
            .unwrap_or(0);
        let origin = match (&package, owned) {
            (Some(p), _) if in_repository(p) => "apt",
            (Some(_), _) => "deb",
            (None, true) if SELF_UPDATING.iter().any(|s| s.eq_ignore_ascii_case(&name)) => "self",
            _ => "manual",
        };
        let age = now.saturating_sub(updated) / 86_400;
        apps.push(AppInfo {
            id: format!("opt:{name}"),
            protected: package.is_some(),
            advice: if package.is_some() {
                format!(
                    "{} Para desinstalarla, usa su paquete apt ({}).",
                    advice(origin, age),
                    package.clone().unwrap_or_default()
                )
            } else {
                advice(origin, age)
            },
            path: dir.display().to_string(),
            version,
            origin,
            package,
            owned_by_user: owned,
            size_bytes: fs_clean::delete_older_than(&dir, None, &[], true).bytes,
            updated_epoch: updated,
            leftovers_bytes: if owned { leftovers(&dir) } else { 0 },
            has_launcher: has_launcher(&dir),
            name,
        });
    }

    // AppImages en las ubicaciones habituales (hasta dos niveles).
    let home = dirs::home_dir().unwrap_or_default();
    for base in [
        "Applications",
        "AppImages",
        "Apps",
        "opt",
        ".local/bin",
        "Descargas",
        "Downloads",
    ] {
        let walker = walkdir::WalkDir::new(home.join(base))
            .max_depth(2)
            .follow_links(false);
        for e in walker
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
        {
            let fname = e.file_name().to_string_lossy().into_owned();
            if !fname.to_lowercase().ends_with(".appimage") {
                continue;
            }
            let meta = e.metadata().ok();
            let updated = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .map(epoch)
                .unwrap_or(0);
            let stem = fname
                .trim_end_matches(".AppImage")
                .trim_end_matches(".appimage");
            let version = stem
                .split(['-', '_'])
                .find(|p| p.chars().next().is_some_and(|c| c.is_ascii_digit()) && p.contains('.'))
                .map(str::to_owned);
            apps.push(AppInfo {
                id: format!("appimage:{}", e.path().display()),
                protected: false,
                name: stem.split(['-', '_']).next().unwrap_or(stem).to_owned(),
                path: e.path().display().to_string(),
                version,
                origin: "appimage",
                package: None,
                owned_by_user: true,
                size_bytes: meta.map(|m| m.len()).unwrap_or(0),
                updated_epoch: updated,
                leftovers_bytes: 0,
                has_launcher: has_launcher(e.path()),
                advice: advice("appimage", now.saturating_sub(updated) / 86_400),
            });
        }
    }
    // Carpetas de /opt que pertenecen a un paquete (directamente según dpkg, o
    // porque su lanzador apunta ahí, p. ej. cuando el postinst la renombra):
    // se muestran una sola vez, como paquete apt.
    let desktop_pkgs: Vec<(String, String)> = desktop_owners()
        .into_iter()
        .filter_map(|(d, pkg)| desktop_entry(&d).get("Exec").map(|e| (e.clone(), pkg)))
        .collect();
    apps.retain(|a| {
        let Some(dir) = a.id.strip_prefix("opt:") else {
            return true;
        };
        let prefix = format!("/opt/{dir}/");
        a.package.is_none() && !desktop_pkgs.iter().any(|(exec, _)| exec.contains(&prefix))
    });
    apps.extend(apt_apps(&owners, now));
    apps.extend(snap_apps(now));
    apps.extend(flatpak_apps(now));
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

#[cfg(test)]
mod tests {
    #[test]
    fn advice_flags_stale_manual_installs() {
        assert!(super::advice("deb", 400).contains("6 meses"));
        assert!(!super::advice("deb", 10).contains("6 meses"));
        assert!(super::advice("apt", 999).contains("apt"));
    }
}

#[cfg(test)]
mod live_tests {
    /// `cargo test -- --ignored --nocapture apps_on_this_machine`
    #[test]
    #[ignore]
    fn apps_on_this_machine() {
        for a in super::list() {
            println!(
                "{:<22} {:<28} {:<8} pkg={:?} user={} {:>6.0}MB restos={:.0}MB launcher={} | {}",
                a.name,
                a.version.clone().unwrap_or_default(),
                a.origin,
                a.package,
                a.owned_by_user,
                a.size_bytes as f64 / 1e6,
                a.leftovers_bytes as f64 / 1e6,
                a.has_launcher,
                a.advice
            );
        }
        for t in crate::app::toolchains::detect_all()
            .into_iter()
            .filter(|t| t.id == "android")
        {
            for v in t.versions {
                println!(
                    "  {} {:.0}MB cur={} wipe={} {:?}",
                    v.label,
                    v.size_bytes.unwrap_or(0) as f64 / 1e6,
                    v.is_current,
                    v.can_wipe,
                    v.extra
                );
            }
        }
    }
}
