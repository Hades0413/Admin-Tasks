//! Instalación de paquetes descargados a mano: `.deb` y AppImage.
//!
//! - **.deb**: se muestra su información (dpkg-deb), se puede comprobar el
//!   SHA-256 que publica el fabricante y se instala con apt (resuelve
//!   dependencias), simulando antes; se cancela si fuera a eliminar algo.
//! - **AppImage**: convención `~/Applications/<App>/<App>.AppImage`, con icono
//!   y lanzador. Su contenido (nombre, icono, categorías) se lee **sin
//!   ejecutarla**: se localiza la imagen SquashFS tras la cabecera ELF y se
//!   abre con `unsquashfs`. Ejecutar código desconocido para instalarlo no es
//!   profesional.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installable {
    pub path: String,
    pub file_name: String,
    /// deb | appimage
    pub kind: String,
    pub size_bytes: u64,
    /// Nombre del paquete o de la app.
    pub name: String,
    pub version: Option<String>,
    pub architecture: Option<String>,
    pub maintainer: Option<String>,
    pub description: Option<String>,
    /// ¿La arquitectura coincide con la del equipo? (solo .deb)
    pub arch_ok: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAppImage {
    pub name: String,
    pub dir: String,
    pub size_bytes: u64,
    pub has_launcher: bool,
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

fn applications_dir() -> PathBuf {
    home().join("Applications")
}

fn launchers_dir() -> PathBuf {
    home().join(".local/share/applications")
}

/// Ruta de un archivo regular dentro de la carpeta del usuario (sin enlaces).
fn checked_file(path: &str, ext: &[&str]) -> AppResult<PathBuf> {
    let p = PathBuf::from(path);
    let canon = fs::canonicalize(&p).map_err(|_| AppError::NotFound(path.to_owned()))?;
    let meta = fs::symlink_metadata(&p)?;
    let lower = path.to_lowercase();
    if !canon.starts_with(home()) || !meta.is_file() || !ext.iter().any(|e| lower.ends_with(e)) {
        return Err(AppError::InvalidInput(
            "archivo no válido (debe estar en tu carpeta personal)".into(),
        ));
    }
    Ok(canon)
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn system_arch() -> String {
    run("/usr/bin/dpkg", &["--print-architecture"])
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| "amd64".into())
}

fn deb_info(path: &Path) -> Installable {
    let p = path.display().to_string();
    let field = |f: &str| {
        run("/usr/bin/dpkg-deb", &["-f", &p, f])
            .map(|s| s.lines().next().unwrap_or("").trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let arch = field("Architecture");
    let sys = system_arch();
    Installable {
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        kind: "deb".into(),
        size_bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        name: field("Package").unwrap_or_else(|| "?".into()),
        version: field("Version"),
        arch_ok: arch.as_deref().is_some_and(|a| a == sys || a == "all"),
        architecture: arch,
        maintainer: field("Maintainer"),
        description: field("Description"),
        path: p,
    }
}

// ── AppImage: lectura sin ejecutarla ──

/// Desplazamiento de la imagen SquashFS: fin de la tabla de secciones del ELF del runtime.
fn squashfs_offset(path: &Path) -> AppResult<u64> {
    let mut f = fs::File::open(path)?;
    let mut h = [0u8; 64];
    f.read_exact(&mut h)?;
    if &h[..4] != b"\x7fELF" {
        return Err(AppError::InvalidInput(
            "no es un AppImage (no tiene cabecera ELF)".into(),
        ));
    }
    let le16 = |o: usize| u64::from(u16::from_le_bytes([h[o], h[o + 1]]));
    let off = match h[4] {
        2 => {
            u64::from_le_bytes(h[0x28..0x30].try_into().unwrap_or_default())
                + le16(0x3A) * le16(0x3C)
        }
        1 => {
            u64::from(u32::from_le_bytes(
                h[0x20..0x24].try_into().unwrap_or_default(),
            )) + le16(0x2E) * le16(0x30)
        }
        _ => return Err(AppError::InvalidInput("ELF no reconocido".into())),
    };
    let mut magic = [0u8; 4];
    f.seek(SeekFrom::Start(off))?;
    f.read_exact(&mut magic)?;
    if &magic != b"hsqs" {
        return Err(AppError::InvalidInput(
            "AppImage de tipo no admitido (sin SquashFS)".into(),
        ));
    }
    Ok(off)
}

/// Extrae solo el .desktop y el icono raíz a una carpeta temporal.
fn extract_metadata(path: &Path, dest: &Path) -> AppResult<()> {
    let offset = squashfs_offset(path)?.to_string();
    let status = Command::new("/usr/bin/unsquashfs")
        .args(["-q", "-n", "-o", &offset, "-d"])
        .arg(dest)
        .arg(path)
        .args(["*.desktop", ".DirIcon", "*.png", "*.svg", "usr/share/icons"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // unsquashfs devuelve error si algún patrón no existe: basta con que haya .desktop
    let _ = status;
    Ok(())
}

fn desktop_field(text: &str, key: &str) -> Option<String> {
    let mut main = false;
    text.lines().find_map(|l| {
        let l = l.trim();
        if l.starts_with('[') {
            main = l == "[Desktop Entry]";
            return None;
        }
        if !main {
            return None;
        }
        l.strip_prefix(key)
            .and_then(|r| r.strip_prefix('='))
            .map(|v| v.trim().to_owned())
    })
}

struct AppImageMeta {
    name: String,
    categories: String,
    comment: String,
    icon: Option<PathBuf>,
}

fn read_appimage(path: &Path, tmp: &Path) -> AppResult<AppImageMeta> {
    extract_metadata(path, tmp)?;
    let desktop = fs::read_dir(tmp)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "desktop"));
    let text = desktop
        .as_ref()
        .and_then(|d| fs::read_to_string(d).ok())
        .unwrap_or_default();
    let fallback = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "App".into());
    let name = desktop_field(&text, "Name").unwrap_or(fallback);
    let icon_name = desktop_field(&text, "Icon").unwrap_or_default();
    // Icono: .DirIcon (a veces enlace a otro archivo del AppImage), el del Icon= o cualquier png/svg raíz
    let dir_icon = tmp.join(".DirIcon");
    let icon = [dir_icon.clone()]
        .into_iter()
        .chain(
            ["png", "svg"]
                .iter()
                .map(|e| tmp.join(format!("{icon_name}.{e}"))),
        )
        .find(|p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0))
        .or_else(|| {
            fs::read_link(&dir_icon)
                .ok()
                .map(|t| tmp.join(t))
                .filter(|p| p.is_file())
        });
    Ok(AppImageMeta {
        name,
        categories: desktop_field(&text, "Categories").unwrap_or_else(|| "Utility;".into()),
        comment: desktop_field(&text, "Comment").unwrap_or_default(),
        icon,
    })
}

/// Nombre de carpeta seguro: letras, números, guiones.
fn folder_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                Some(c)
            } else if c == ' ' {
                None
            } else {
                Some('-')
            }
        })
        .collect();
    let s = s.trim_matches('-').to_owned();
    if s.is_empty() {
        "App".into()
    } else {
        s.chars().take(60).collect()
    }
}

fn appimage_info(path: &Path) -> Installable {
    let tmp = std::env::temp_dir().join(format!("at-appimage-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let meta = read_appimage(path, &tmp);
    let _ = fs::remove_dir_all(&tmp);
    let (name, description) = match meta {
        Ok(m) => (m.name, Some(m.comment).filter(|c| !c.is_empty())),
        Err(e) => (
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Some(e.to_string()),
        ),
    };
    Installable {
        path: path.display().to_string(),
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        kind: "appimage".into(),
        size_bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        name,
        version: None,
        architecture: None,
        maintainer: None,
        description,
        arch_ok: true,
    }
}

/// .deb y AppImage de la carpeta Descargas (y de la ruta extra indicada).
pub fn list_installables(extra: Option<&str>) -> AppResult<Vec<Installable>> {
    let mut dirs: Vec<PathBuf> = dirs::download_dir().into_iter().collect();
    if let Some(e) = extra.filter(|e| !e.trim().is_empty()) {
        let p = fs::canonicalize(e).map_err(|_| AppError::NotFound(e.to_owned()))?;
        if !p.starts_with(home()) {
            return Err(AppError::InvalidInput(
                "la carpeta debe estar dentro de tu carpeta personal".into(),
            ));
        }
        dirs.push(p);
    }
    let mut out = Vec::new();
    for d in dirs {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let lower = p.to_string_lossy().to_lowercase();
            if lower.ends_with(".deb") {
                out.push(deb_info(&p));
            } else if lower.ends_with(".appimage") {
                out.push(appimage_info(&p));
            }
        }
    }
    out.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(out)
}

/// SHA-256 del archivo, para compararlo con el que publica el fabricante.
pub fn sha256(path: &str) -> AppResult<String> {
    let p = checked_file(path, &[".deb", ".appimage"])?;
    run("/usr/bin/sha256sum", &[&p.display().to_string()])
        .and_then(|s| s.split_whitespace().next().map(str::to_owned))
        .ok_or_else(|| AppError::Internal("no se pudo calcular el SHA-256".into()))
}

fn verify(path: &Path, expected: Option<&str>) -> AppResult<()> {
    let Some(want) = expected
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
    else {
        return Ok(());
    };
    if want.len() != 64 || !want.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::InvalidInput(
            "el SHA-256 debe tener 64 caracteres hexadecimales".into(),
        ));
    }
    let got = sha256(&path.display().to_string())?;
    if got != want {
        return Err(AppError::InvalidInput(
            "¡El SHA-256 no coincide! El archivo puede estar dañado o manipulado: no se instala"
                .into(),
        ));
    }
    Ok(())
}

/// Id de la tarea del helper que instala el .deb (tras comprobar archivo y checksum).
pub fn deb_task(path: &str, expected_sha256: Option<&str>) -> AppResult<String> {
    let p = checked_file(path, &[".deb"])?;
    let info = deb_info(&p);
    if !info.arch_ok {
        return Err(AppError::InvalidInput(format!(
            "arquitectura {} distinta de la del equipo ({})",
            info.architecture.unwrap_or_default(),
            system_arch()
        )));
    }
    verify(&p, expected_sha256)?;
    Ok(format!("apt-install-file:{}", p.display()))
}

/// Instala una AppImage al estilo profesional: ~/Applications/<App>/, icono y lanzador.
pub fn install_appimage(
    path: &str,
    expected_sha256: Option<&str>,
    no_sandbox: bool,
) -> AppResult<TaskReport> {
    let src = checked_file(path, &[".appimage"])?;
    verify(&src, expected_sha256)?;
    let tmp = std::env::temp_dir().join(format!("at-appimage-install-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let meta = read_appimage(&src, &tmp)?;
    let folder = folder_name(&meta.name);
    let dir = applications_dir().join(&folder);
    fs::create_dir_all(&dir)?;
    let dest = dir.join(format!("{folder}.AppImage"));
    fs::copy(&src, &dest)?;
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o755))?;
    let icon_path = meta.icon.as_ref().map(|i| {
        let ext = i
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| *e == "svg")
            .unwrap_or("png");
        let target = dir.join(format!("icon.{ext}"));
        let _ = fs::copy(i, &target);
        target
    });
    let _ = fs::remove_dir_all(&tmp);
    // Lanzador
    fs::create_dir_all(launchers_dir())?;
    let exec = format!(
        "\"{}\"{} %U",
        dest.display(),
        if no_sandbox { " --no-sandbox" } else { "" }
    );
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={exec}\nIcon={}\nCategories={}\nTerminal=false\nStartupNotify=true\nX-AdminTasks-AppImage=true\n",
        meta.name.replace('\n', " "),
        meta.comment.replace('\n', " "),
        icon_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "application-x-executable".into()),
        meta.categories,
    );
    let launcher = launchers_dir().join(format!("appimage-{}.desktop", folder.to_lowercase()));
    fs::write(&launcher, desktop)?;
    let _ = Command::new("/usr/bin/update-desktop-database")
        .arg(launchers_dir())
        .status();
    Ok(TaskReport {
        task: "appimage:install".into(),
        ok: true,
        message: format!("{} instalada en {}", meta.name, dir.display()),
        freed_bytes: 0,
        kept_back: 0,
        output: String::new(),
    })
}

pub fn installed_appimages() -> Vec<InstalledAppImage> {
    let mut v: Vec<InstalledAppImage> = fs::read_dir(applications_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let dir = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let image = fs::read_dir(&dir).ok()?.flatten().find(|f| {
                f.path()
                    .to_string_lossy()
                    .to_lowercase()
                    .ends_with(".appimage")
            })?;
            Some(InstalledAppImage {
                size_bytes: fs::metadata(image.path()).map(|m| m.len()).unwrap_or(0),
                has_launcher: launchers_dir()
                    .join(format!("appimage-{}.desktop", name.to_lowercase()))
                    .exists(),
                dir: dir.display().to_string(),
                name,
            })
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Desinstala una AppImage de ~/Applications (carpeta, lanzador e icono).
pub fn remove_appimage(name: &str) -> AppResult<TaskReport> {
    if folder_name(name) != name {
        return Err(AppError::InvalidInput("nombre no válido".into()));
    }
    let dir = applications_dir().join(name);
    let freed = crate::app::toolchains::remove_dir_within(&dir, &applications_dir())?;
    let _ =
        fs::remove_file(launchers_dir().join(format!("appimage-{}.desktop", name.to_lowercase())));
    let _ = Command::new("/usr/bin/update-desktop-database")
        .arg(launchers_dir())
        .status();
    Ok(TaskReport {
        task: "appimage:remove".into(),
        ok: true,
        message: format!("{name} desinstalada"),
        freed_bytes: freed,
        kept_back: 0,
        output: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names() {
        assert_eq!(folder_name("Lunar Client"), "LunarClient");
        assert_eq!(folder_name("../../etc"), "etc");
        assert_eq!(folder_name("Appium Inspector"), "AppiumInspector");
        assert_eq!(folder_name("¿?"), "App");
    }

    #[test]
    fn desktop_fields() {
        let t = "[Desktop Entry]\nName=Responsively App\nIcon=responsively\nCategories=Development;\n[Desktop Action x]\nName=Otra\n";
        assert_eq!(
            desktop_field(t, "Name").as_deref(),
            Some("Responsively App")
        );
        assert_eq!(
            desktop_field(t, "Categories").as_deref(),
            Some("Development;")
        );
        assert_eq!(desktop_field(t, "Exec"), None);
    }

    #[test]
    fn rejects_non_appimage() {
        let f = std::env::temp_dir().join(format!("at-not-appimage-{}", std::process::id()));
        fs::write(&f, b"no soy un elf").unwrap();
        assert!(squashfs_offset(&f).is_err());
        fs::remove_file(&f).unwrap();
    }

    #[test]
    #[ignore = "lee AppImages reales sin ejecutarlas: cargo test -- --ignored --nocapture"]
    fn reads_real_appimages() {
        for f in ["responsively.AppImage", "appium-inspector.AppImage"] {
            let p = home().join(".local/opt/appimages").join(f);
            if p.exists() {
                let tmp = std::env::temp_dir().join(format!("at-test-{f}"));
                let m = read_appimage(&p, &tmp).unwrap();
                println!(
                    "{f}: nombre={:?} categorías={:?} icono={:?}",
                    m.name,
                    m.categories,
                    m.icon.is_some()
                );
                let _ = fs::remove_dir_all(&tmp);
            }
        }
    }
}
