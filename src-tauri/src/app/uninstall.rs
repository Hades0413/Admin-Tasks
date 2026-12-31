//! Desinstalación completa («sin dejar rastro»).
//!
//! 1. Se identifica la aplicación por su id del inventario (nunca por ruta libre).
//! 2. Se calculan sus restos: configuración, caché y datos de la carpeta personal,
//!    lanzadores, autoarranque, servicios de usuario y repositorio apt + clave.
//! 3. El usuario elige qué restos borrar; el backend vuelve a calcularlos y solo
//!    acepta rutas de esa lista.
//! 4. Lo que exige root va en un único lote al helper (una contraseña).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::app::applications::{self, AppInfo, desktop_entry, desktop_owners};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;
use crate::helper::fs_clean;
use crate::infra::privileged;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Residue {
    pub path: String,
    pub kind: &'static str,
    pub size_bytes: u64,
    /// Requiere root (repositorio o clave de apt).
    pub system: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPlan {
    pub app: AppInfo,
    /// Qué hará el paso principal (y si pide contraseña).
    pub main_action: String,
    pub needs_password: bool,
    /// Paquetes que apt eliminará (simulación).
    pub apt_removals: Vec<String>,
    pub blocked_reason: Option<String>,
    pub residues: Vec<Residue>,
    pub running: bool,
}

/// Palabras demasiado genéricas para buscar restos con ellas.
const GENERIC: &[&str] = &[
    "app",
    "apps",
    "desktop",
    "linux",
    "bin",
    "electron",
    "java",
    "google",
    "opt",
    "share",
    "data",
    "config",
    "cache",
    "snap",
    "flatpak",
    "gnome",
    "ubuntu",
    "applications",
    "launcher",
    "client",
    "studio",
    "main",
    "x8664",
    "amd64",
    "appimage",
    "browser",
    "stable",
    "release",
    "editor",
];
/// Carpetas de la home que nunca se proponen como restos.
const NEVER: &[&str] = &[
    "ssh",
    "gnupg",
    "pki",
    "local",
    "config",
    "cache",
    "var",
    "snap",
    "dbus",
    "icons",
    "themes",
    "fonts",
    "nv",
    "mozilla",
    "thunderbird",
    "bashrc",
    "profile",
    "gitconfig",
    "npm",
    "nvm",
    "cargo",
    "rustup",
    "gradle",
    "m2",
    "android",
    "keepassxc",
    "gconf",
    "systemd",
    "autostart",
    "applications",
    "trash",
    "keyrings",
    "gtk30",
    "gtk40",
    "dconf",
    "pulse",
    "evolution",
    "nautilus",
    "gvfsmetadata",
    "recentlyusedxbel",
];

fn norm(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase()
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/nonexistent"))
}

fn size_of(p: &Path) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs_clean::delete_older_than(p, None, &[], true).bytes,
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn find_app(id: &str) -> AppResult<AppInfo> {
    applications::list()
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| AppError::NotFound(format!("aplicación {id}")))
}

/// Archivos .desktop (sistema y usuario) relacionados con la app.
fn related_desktops(app: &AppInfo) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(pkg) = &app.package {
        out.extend(
            desktop_owners()
                .into_iter()
                .filter(|(_, p)| p == pkg)
                .map(|(d, _)| d),
        );
    }
    let needle = match app.id.split_once(':') {
        Some(("opt", dir)) => Some(format!("/opt/{dir}")),
        Some(("appimage", path)) => Some(path.to_owned()),
        Some(("snap", name)) => Some(format!("/snap/bin/{name}")),
        Some(("flatpak", fid)) => Some(fid.to_owned()),
        _ => None,
    };
    if let Some(needle) = needle {
        for dir in [
            PathBuf::from("/usr/share/applications"),
            home().join(".local/share/applications"),
            PathBuf::from("/var/lib/snapd/desktop/applications"),
        ] {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                if fs::read_to_string(e.path()).is_ok_and(|c| c.contains(&needle)) {
                    out.push(e.path());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Nombres con los que la app suele crear sus carpetas.
fn tokens(app: &AppInfo, desktops: &[PathBuf]) -> BTreeSet<String> {
    let mut t = BTreeSet::new();
    let (_, key) = app.id.split_once(':').unwrap_or(("", &app.id));
    match app.origin {
        "flatpak" => {
            t.insert(key.rsplit('.').next().unwrap_or(key).to_owned());
        }
        "appimage" => {
            t.insert(app.name.clone());
        }
        _ => {
            t.insert(key.to_owned());
        }
    }
    t.insert(app.name.clone());
    if let Some(p) = &app.package {
        t.insert(p.clone());
    }
    for d in desktops {
        let e = desktop_entry(d);
        if let Some(stem) = d.file_stem() {
            t.insert(
                stem.to_string_lossy()
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            );
        }
        for k in ["StartupWMClass", "Name"] {
            if let Some(v) = e.get(k) {
                t.insert(v.clone());
            }
        }
        if let Some(exec) = e.get("Exec") {
            let bin = exec
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_matches('"');
            if let Some(b) = Path::new(bin).file_name() {
                t.insert(b.to_string_lossy().into_owned());
            }
        }
    }
    t.into_iter()
        .map(|x| norm(&x))
        .filter(|x| x.len() >= 4 && !GENERIC.contains(&x.as_str()))
        .collect()
}

fn matches(name: &str, tokens: &BTreeSet<String>) -> bool {
    let n = norm(name.trim_start_matches('.'));
    if n.len() < 3 || NEVER.contains(&n.as_str()) {
        return false;
    }
    tokens.iter().any(|t| {
        n == *t
            || (t.len() >= 6 && n.starts_with(t.as_str()))
            || (n.len() >= 6 && t.starts_with(&n))
    })
}

fn user_residues(app: &AppInfo, tokens: &BTreeSet<String>, desktops: &[PathBuf]) -> Vec<Residue> {
    let h = home();
    let mut found: Vec<(PathBuf, &'static str)> = Vec::new();
    let (_, key) = app.id.split_once(':').unwrap_or(("", ""));

    // Ubicaciones fijas por tipo de paquete.
    match app.origin {
        "flatpak" => found.push((h.join(".var/app").join(key), "datos")),
        "snap" => found.push((h.join("snap").join(key), "datos")),
        _ => {}
    }
    let bases: [(&str, &'static str); 5] = [
        (".config", "configuración"),
        (".local/share", "datos"),
        (".cache", "caché"),
        (".local/state", "estado"),
        ("", "carpeta oculta"),
    ];
    for (base, kind) in bases {
        let dir = h.join(base);
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if base.is_empty() && !name.starts_with('.') {
                continue; // en la home solo carpetas ocultas (nunca Documentos, Descargas…)
            }
            if matches(&name, tokens) {
                found.push((e.path(), kind));
            }
            // Fabricantes que agrupan sus productos (Google/AndroidStudio…, JetBrains/PyCharm…).
            if ["Google", "JetBrains", "Microsoft"].contains(&name.as_str()) {
                for sub in fs::read_dir(e.path()).into_iter().flatten().flatten() {
                    if matches(&sub.file_name().to_string_lossy(), tokens) {
                        found.push((sub.path(), kind));
                    }
                }
            }
        }
    }
    // Lanzadores y autoarranque del usuario.
    for (dir, kind) in [
        (h.join(".local/share/applications"), "lanzador"),
        (h.join(".config/autostart"), "autoarranque"),
    ] {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let stem = e
                .path()
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if desktops.contains(&e.path()) || matches(&stem, tokens) {
                found.push((e.path(), kind));
            }
        }
    }
    for e in fs::read_dir(h.join(".config/systemd/user"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let stem = e
            .path()
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if e.path().is_file() && matches(&stem, tokens) {
            found.push((e.path(), "servicio de usuario"));
        }
    }
    // AppImage en su propia carpeta (~/Applications/X/X.AppImage): la carpeta entera.
    if app.origin == "appimage"
        && let Some(parent) = Path::new(key)
            .parent()
            .filter(|p| *p != h.join("Applications") && p.starts_with(&h) && p != &h)
        {
            found.push((parent.to_path_buf(), "carpeta de la aplicación"));
        }

    found.sort();
    found.dedup_by(|a, b| a.0 == b.0);
    // Quita los anidados dentro de otro resto ya propuesto.
    let paths: Vec<PathBuf> = found.iter().map(|(p, _)| p.clone()).collect();
    found
        .into_iter()
        .filter(|(p, _)| p.exists() && !paths.iter().any(|o| o != p && p.starts_with(o)))
        .map(|(p, kind)| Residue {
            size_bytes: size_of(&p),
            path: p.display().to_string(),
            kind,
            system: false,
        })
        .collect()
}

/// Repositorio apt y su clave, si el paquete vino de un repositorio propio.
fn system_residues(app: &AppInfo, tokens: &BTreeSet<String>) -> Vec<Residue> {
    if app.origin != "apt" && app.origin != "deb" {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in fs::read_dir("/etc/apt/sources.list.d")
        .into_iter()
        .flatten()
        .flatten()
    {
        let fname = e.file_name().to_string_lossy().into_owned();
        let stem = norm(fname.split('.').next().unwrap_or_default());
        if fname.starts_with("ubuntu")
            || stem.len() < 5
            || !tokens
                .iter()
                .any(|t| t.starts_with(&stem) || stem.starts_with(t.as_str()))
        {
            continue;
        }
        let content = fs::read_to_string(e.path()).unwrap_or_default();
        out.push(Residue {
            path: e.path().display().to_string(),
            kind: "repositorio apt",
            size_bytes: 0,
            system: true,
        });
        for token in content.split(|c: char| c.is_whitespace() || c == ']' || c == '[') {
            if let Some(k) = token
                .strip_prefix("signed-by=")
                .or_else(|| token.strip_prefix("Signed-By:"))
                .filter(|k| k.starts_with('/'))
                && Path::new(k).is_file()
                    && !Path::new(k)
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("ubuntu"))
                {
                    out.push(Residue {
                        path: k.to_owned(),
                        kind: "clave del repositorio",
                        size_bytes: 0,
                        system: true,
                    });
                }
        }
    }
    out.dedup_by(|a, b| a.path == b.path);
    out
}

fn is_running(app: &AppInfo, tokens: &BTreeSet<String>) -> bool {
    let (_, key) = app.id.split_once(':').unwrap_or(("", ""));
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            let Ok(exe) = fs::read_link(e.path().join("exe")) else {
                return false;
            };
            let exe = exe.to_string_lossy();
            match app.origin {
                "opt" | "self" | "manual" => exe.starts_with(&format!("/opt/{key}/")),
                "appimage" => fs::read(e.path().join("cmdline"))
                    .is_ok_and(|c| String::from_utf8_lossy(&c).contains(key)),
                _ => Path::new(&*exe)
                    .file_name()
                    .is_some_and(|n| tokens.contains(&norm(&n.to_string_lossy()))),
            }
        })
}

fn apt_simulation(pkg: &str) -> Vec<String> {
    std::process::Command::new("apt-get")
        .args(["-s", "purge", pkg])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.strip_prefix("Purg ").or_else(|| l.strip_prefix("Remv ")))
                .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub fn plan(id: &str) -> AppResult<UninstallPlan> {
    let app = find_app(id)?;
    let desktops = related_desktops(&app);
    let toks = tokens(&app, &desktops);
    let (kind, key) = app.id.split_once(':').unwrap_or(("", ""));
    let mut apt_removals = Vec::new();
    let mut blocked = app.protected.then(|| app.advice.clone());
    let (main_action, needs_password) = match kind {
        "apt" => {
            apt_removals = apt_simulation(key);
            if let Some(bad) = apt_removals.iter().find(|p| {
                crate::helper::PROTECTED_PACKAGES.contains(&p.split(':').next().unwrap_or(p))
            }) {
                blocked = Some(format!(
                    "Desinstalar {key} eliminaría también «{bad}», que es esencial para el sistema."
                ));
            }
            (
                format!("apt purge {key} (paquete y su configuración del sistema) + autoremove"),
                true,
            )
        }
        "snap" => (
            format!("snap remove --purge {key} (incluye sus datos y snapshots)"),
            true,
        ),
        "flatpak" => (
            format!("flatpak uninstall --delete-data {key}"),
            !app.owned_by_user,
        ),
        "opt" => (format!("Borrar /opt/{key}"), !app.owned_by_user),
        "appimage" => (format!("Borrar {key}"), false),
        _ => {
            return Err(AppError::InvalidInput(
                "tipo de aplicación desconocido".into(),
            ));
        }
    };
    let mut residues = user_residues(&app, &toks, &desktops);
    residues.extend(system_residues(&app, &toks));
    let needs_password = needs_password || residues.iter().any(|r| r.system);
    Ok(UninstallPlan {
        running: is_running(&app, &toks),
        app,
        main_action,
        needs_password,
        apt_removals,
        blocked_reason: blocked,
        residues,
    })
}

/// Ejecuta la desinstalación y borra los restos elegidos.
pub async fn run(id: &str, selected_residues: &[String]) -> AppResult<Vec<TaskReport>> {
    let plan = tokio::task::spawn_blocking({
        let id = id.to_owned();
        move || plan(&id)
    })
    .await??;
    if let Some(reason) = &plan.blocked_reason {
        return Err(AppError::InvalidInput(reason.clone()));
    }
    // Solo se aceptan restos que el backend acaba de calcular.
    let chosen: Vec<&Residue> = plan
        .residues
        .iter()
        .filter(|r| selected_residues.contains(&r.path))
        .collect();
    let (kind, key) = plan.app.id.split_once(':').unwrap_or(("", ""));
    let mut reports = Vec::new();
    let mut root_tasks = Vec::new();

    match kind {
        "apt" => root_tasks.push(format!("apt-purge:{key}")),
        "snap" => root_tasks.push(format!("snap-remove:{key}")),
        "flatpak" if !plan.app.owned_by_user => root_tasks.push(format!("flatpak-remove:{key}")),
        "opt" if !plan.app.owned_by_user => root_tasks.push(format!("opt-remove:{key}")),
        _ => {}
    }
    for r in chosen.iter().filter(|r| r.system) {
        let file = Path::new(&r.path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        root_tasks.push(if r.kind == "repositorio apt" {
            format!("apt-source-remove:{file}")
        } else {
            format!("keyring-remove:{file}")
        });
    }
    // Las fuentes antes que las claves (una clave solo se borra si ya nadie la usa).
    root_tasks.sort_by_key(|t| (t.starts_with("keyring-"), t.starts_with("apt-source-")));
    if !root_tasks.is_empty() {
        let r = privileged::run_root_tasks(&root_tasks, |_| {}).await?;
        let main_failed = r.first().is_some_and(|x| !x.ok)
            && !root_tasks[0].starts_with("apt-source")
            && !root_tasks[0].starts_with("keyring");
        reports.extend(r);
        if main_failed {
            return Ok(reports); // si no se desinstaló, no se borran sus datos
        }
    }

    // Pasos principales sin root.
    let h = home();
    match kind {
        "flatpak" if plan.app.owned_by_user => {
            let out = tokio::process::Command::new("flatpak")
                .args([
                    "uninstall",
                    "--user",
                    "--noninteractive",
                    "-y",
                    "--delete-data",
                    key,
                ])
                .output()
                .await?;
            let ok = out.status.success();
            reports.push(TaskReport {
                task: "flatpak".into(),
                ok,
                message: if ok {
                    format!("Flatpak {key} eliminado con sus datos")
                } else {
                    "flatpak devolvió un error".into()
                },
                freed_bytes: plan.app.size_bytes,
                kept_back: 0,
                output: String::from_utf8_lossy(&out.stderr).into_owned(),
            });
            if !ok {
                return Ok(reports);
            }
        }
        "opt" if plan.app.owned_by_user => {
            let dir = Path::new("/opt").join(key);
            let valid = !key.contains('/')
                && fs::symlink_metadata(&dir)
                    .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink());
            if !valid {
                return Err(AppError::InvalidInput("carpeta de /opt no válida".into()));
            }
            fs::remove_dir_all(&dir)?;
            reports.push(TaskReport {
                task: "opt".into(),
                ok: true,
                message: format!("/opt/{key} eliminado"),
                freed_bytes: plan.app.size_bytes,
                kept_back: 0,
                output: String::new(),
            });
        }
        "appimage" => {
            let p = Path::new(key);
            if !p.starts_with(&h) || !fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) {
                return Err(AppError::InvalidInput("AppImage no válida".into()));
            }
            fs::remove_file(p)?;
            reports.push(TaskReport {
                task: "appimage".into(),
                ok: true,
                message: format!("{} eliminada", plan.app.name),
                freed_bytes: plan.app.size_bytes,
                kept_back: 0,
                output: String::new(),
            });
        }
        _ => {}
    }

    // Restos de la carpeta personal.
    let mut freed = 0;
    let mut removed = 0;
    let mut failed = Vec::new();
    for r in chosen.iter().filter(|r| !r.system) {
        let p = Path::new(&r.path);
        if !p.starts_with(&h) || p == h {
            continue;
        }
        let res = match fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => fs::remove_dir_all(p),
            Ok(_) => fs::remove_file(p),
            Err(_) => continue,
        };
        match res {
            Ok(()) => {
                freed += r.size_bytes;
                removed += 1;
            }
            Err(e) => failed.push(format!("{}: {e}", r.path)),
        }
    }
    if removed > 0 || !failed.is_empty() {
        reports.push(TaskReport {
            task: "residues".into(),
            ok: failed.is_empty(),
            message: format!("{removed} restos eliminados de tu carpeta personal"),
            freed_bytes: freed,
            kept_back: 0,
            output: failed.join("\n"),
        });
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| norm(s)).collect()
    }

    #[test]
    fn residue_matching_is_conservative() {
        let t = toks(&["Postman", "android-studio", "code"]);
        assert!(matches("Postman", &t));
        assert!(matches("Code", &t));
        assert!(
            matches("AndroidStudio2026.2.2", &t),
            "prefijo de un token largo"
        );
        assert!(
            !matches("code-server-x", &toks(&["code"])),
            "tokens cortos solo coinciden exactos"
        );
        assert!(!matches(".ssh", &toks(&["ssh"])));
        assert!(!matches("Documentos", &t));
    }
}

#[cfg(test)]
mod live_tests {
    /// `cargo test -- --ignored --nocapture uninstall_plans`
    #[test]
    #[ignore]
    fn uninstall_plans() {
        let apps = crate::app::applications::list();
        println!("{} aplicaciones", apps.len());
        for a in &apps {
            println!(
                "  {:<10} {:<34} {:<9} prot={} {:.0}MB",
                a.origin,
                a.name,
                a.version
                    .clone()
                    .unwrap_or_default()
                    .chars()
                    .take(20)
                    .collect::<String>(),
                a.protected,
                a.size_bytes as f64 / 1e6
            );
        }
        for id in [
            "opt:Postman",
            "apt:teamviewer",
            "snap:chatgpt-desktop-linux",
            "flatpak:org.vinegarhq.Sober",
            "apt:code",
            "opt:android-studio",
        ] {
            let Some(a) = apps.iter().find(|a| a.id == id) else {
                println!("-- {id}: no encontrada");
                continue;
            };
            let p = super::plan(&a.id).unwrap();
            println!(
                "\n== {} → {} (pwd={}, running={}, blocked={:?}) apt={:?}",
                a.name,
                p.main_action,
                p.needs_password,
                p.running,
                p.blocked_reason,
                p.apt_removals
            );
            for r in p.residues {
                println!(
                    "     [{}] {} {:.0}MB{}",
                    r.kind,
                    r.path,
                    r.size_bytes as f64 / 1e6,
                    if r.system { " (root)" } else { "" }
                );
            }
        }
    }
}
