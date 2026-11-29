//! Exportar e importar la configuración de Admin Tasks (ajustes, catálogos y
//! perfiles) en un único archivo JSON, para llevarla a otro equipo o
//! recuperarla tras formatear. Nunca incluye claves ni contraseñas (esas están
//! en el llavero del escritorio).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::settings::Settings;
use crate::error::{AppError, AppResult};

const FORMAT: &str = "admin-tasks-config";
/// Archivos editables por el usuario en ~/.config/admin-tasks/.
const FILES: &[&str] = &["apps.toml", "profiles.toml", "catalog.toml"];

#[derive(Debug, Serialize, Deserialize)]
struct Bundle {
    format: String,
    version: u32,
    app_version: String,
    settings: Settings,
    #[serde(default)]
    files: std::collections::BTreeMap<String, String>,
}

fn checked_path(p: &str) -> AppResult<PathBuf> {
    let path = crate::util::expand_home(p);
    if !path.is_absolute()
        || p.contains("..")
        || path.extension().and_then(|e| e.to_str()) != Some("json")
    {
        return Err(AppError::InvalidInput(
            "usa una ruta absoluta terminada en .json".into(),
        ));
    }
    Ok(path)
}

pub fn default_path() -> String {
    let docs = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    docs.join("admin-tasks-config.json").display().to_string()
}

pub fn export(settings: &Settings, path: &str) -> AppResult<String> {
    let path = checked_path(path)?;
    let dir = Settings::config_dir()
        .ok_or_else(|| AppError::Config("sin carpeta de configuración".into()))?;
    let files = FILES
        .iter()
        .filter_map(|f| {
            fs::read_to_string(dir.join(f))
                .ok()
                .map(|c| ((*f).to_owned(), c))
        })
        .collect();
    let bundle = Bundle {
        format: FORMAT.into(),
        version: 1,
        app_version: env!("CARGO_PKG_VERSION").into(),
        settings: settings.clone(),
        files,
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &path,
        serde_json::to_string_pretty(&bundle).map_err(|e| AppError::Internal(e.to_string()))?,
    )?;
    Ok(path.display().to_string())
}

fn validate_file(name: &str, content: &str) -> AppResult<()> {
    match name {
        "apps.toml" => crate::app::apps_catalog::parse(content).map(|_| ()),
        "profiles.toml" => crate::app::profiles::parse(content).map(|_| ()),
        "catalog.toml" => crate::app::catalog::Catalog::parse(content).map(|_| ()),
        other => Err(AppError::InvalidInput(format!(
            "archivo no permitido: {other}"
        ))),
    }
}

/// Importa: valida todo antes de escribir y guarda copia de lo anterior (`.bak`).
pub fn import(path: &str) -> AppResult<Settings> {
    let path = checked_path(path)?;
    let raw =
        fs::read_to_string(&path).map_err(|_| AppError::NotFound(path.display().to_string()))?;
    if raw.len() > 2_000_000 {
        return Err(AppError::InvalidInput("archivo demasiado grande".into()));
    }
    let bundle: Bundle = serde_json::from_str(&raw)
        .map_err(|e| AppError::InvalidInput(format!("no es una configuración válida: {e}")))?;
    if bundle.format != FORMAT || bundle.version != 1 {
        return Err(AppError::InvalidInput(
            "no es un archivo de configuración de Admin Tasks".into(),
        ));
    }
    for (name, content) in &bundle.files {
        validate_file(name, content).map_err(|e| AppError::InvalidInput(format!("{name}: {e}")))?;
    }
    let dir = Settings::config_dir()
        .ok_or_else(|| AppError::Config("sin carpeta de configuración".into()))?;
    fs::create_dir_all(&dir)?;
    for f in FILES.iter().chain(std::iter::once(&"settings.toml")) {
        let p = dir.join(f);
        if p.exists() {
            let _ = fs::copy(&p, dir.join(format!("{f}.bak")));
        }
    }
    for (name, content) in &bundle.files {
        fs::write(dir.join(Path::new(name)), content)?;
    }
    let settings = bundle.settings.sanitized();
    settings.save()?;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_paths_and_files() {
        assert!(checked_path("relativa.json").is_err());
        assert!(checked_path("/tmp/x.txt").is_err());
        assert!(checked_path("/tmp/../etc/x.json").is_err());
        assert!(checked_path("~/Documentos/c.json").is_ok());
        assert!(validate_file("../../.bashrc", "x").is_err());
        assert!(validate_file("apps.toml", "esto no es toml [[").is_err());
    }
}
