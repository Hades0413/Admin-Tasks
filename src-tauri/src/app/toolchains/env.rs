//! Variables de entorno gestionadas por la app (p. ej. `JAVA_HOME`).
//!
//! - `~/.config/admin-tasks/env.sh`: lo carga la shell (bash/zsh).
//! - `~/.config/environment.d/90-admin-tasks.conf`: lo carga la sesión
//!   gráfica (IntelliJ, Android Studio…) en el próximo inicio de sesión.
//! - La integración añade **una sola vez** un bloque marcado al final de
//!   `~/.bashrc` / `~/.zshrc`, tras copiar el original a `*.admin-tasks.bak`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use super::common::home;
use crate::app::settings::Settings;
use crate::error::{AppError, AppResult};

const BEGIN: &str = "# >>> admin-tasks >>>";
const END: &str = "# <<< admin-tasks <<<";
const RC_FILES: &[&str] = &[".bashrc", ".zshrc"];

/// Variables que la app sabe gestionar (y cómo amplían el PATH).
const MANAGED: &[(&str, Option<&str>)] = &[("JAVA_HOME", Some("bin"))];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellIntegration {
    pub enabled: bool,
    pub rc_files: Vec<String>,
    pub env_file: String,
    pub variables: BTreeMap<String, String>,
}

fn env_file() -> AppResult<PathBuf> {
    Settings::config_dir()
        .map(|d| d.join("env.sh"))
        .ok_or_else(|| AppError::Config("sin carpeta de configuración".into()))
}

fn environment_d_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("environment.d/90-admin-tasks.conf"))
}

fn existing_rc_files() -> Vec<PathBuf> {
    RC_FILES
        .iter()
        .map(|f| home().join(f))
        .filter(|p| p.is_file())
        .collect()
}

pub fn status() -> ShellIntegration {
    let rc: Vec<PathBuf> = existing_rc_files();
    let enabled = rc
        .iter()
        .any(|p| fs::read_to_string(p).is_ok_and(|c| c.contains(BEGIN)));
    ShellIntegration {
        enabled,
        rc_files: rc.iter().map(|p| p.display().to_string()).collect(),
        env_file: env_file()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        variables: read_vars(),
    }
}

/// Añade el bloque de carga a los archivos de la shell (idempotente).
pub fn enable() -> AppResult<()> {
    let rc = existing_rc_files();
    if rc.is_empty() {
        return Err(AppError::NotFound("no hay ~/.bashrc ni ~/.zshrc".into()));
    }
    // Si ~/.bashrc es un enlace (dotfiles con stow, chezmoi…), escribir en él
    // modificaría el repositorio del usuario: se pide añadir la línea a mano.
    if let Some(linked) = rc
        .iter()
        .find(|p| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()))
    {
        return Err(AppError::InvalidInput(format!(
            "{} es un enlace (dotfiles): no se modifica. Añade tú esta línea en tu configuración: \
             [ -f \"$HOME/.config/admin-tasks/env.sh\" ] && . \"$HOME/.config/admin-tasks/env.sh\"",
            linked.display()
        )));
    }
    let block = format!(
        "\n{BEGIN}\n# Variables gestionadas por Admin Tasks (versión de Java, etc.). No editar a mano.\n[ -f \"$HOME/.config/admin-tasks/env.sh\" ] && . \"$HOME/.config/admin-tasks/env.sh\"\n{END}\n"
    );
    for path in rc {
        let content = fs::read_to_string(&path)?;
        if content.contains(BEGIN) {
            continue;
        }
        let backup = path.with_extension("admin-tasks.bak");
        let backup = if path.extension().is_none() {
            PathBuf::from(format!("{}.admin-tasks.bak", path.display()))
        } else {
            backup
        };
        fs::copy(&path, &backup)?;
        fs::write(&path, format!("{content}{block}"))?;
    }
    write_files(&read_vars())
}

/// Quita el bloque de los archivos de la shell.
pub fn disable() -> AppResult<()> {
    for path in existing_rc_files() {
        let content = fs::read_to_string(&path)?;
        if let (Some(start), Some(end)) = (content.find(BEGIN), content.find(END)) {
            let before = content[..start].trim_end_matches('\n');
            let after = &content[end + END.len()..];
            fs::write(
                &path,
                format!("{before}\n{}", after.trim_start_matches('\n')),
            )?;
        }
    }
    Ok(())
}

pub fn read_vars() -> BTreeMap<String, String> {
    let Ok(content) = env_file().and_then(|p| fs::read_to_string(p).map_err(AppError::from)) else {
        return BTreeMap::new();
    };
    content
        .lines()
        .filter_map(|l| l.strip_prefix("export "))
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| MANAGED.iter().any(|(m, _)| m == k))
        .map(|(k, v)| (k.to_owned(), v.trim_matches('"').to_owned()))
        .collect()
}

fn valid_value(v: &str) -> bool {
    v.starts_with('/')
        && !v
            .chars()
            .any(|c| matches!(c, '"' | '\'' | '$' | '`' | '\\' | '\n' | ';' | '&' | '|'))
}

pub fn set_var(key: &str, value: &str) -> AppResult<()> {
    if !MANAGED.iter().any(|(k, _)| *k == key) {
        return Err(AppError::InvalidInput(format!(
            "variable no gestionada: {key}"
        )));
    }
    if !valid_value(value) {
        return Err(AppError::InvalidInput("valor no permitido".into()));
    }
    let mut vars = read_vars();
    vars.insert(key.to_owned(), value.to_owned());
    write_files(&vars)
}

fn write_files(vars: &BTreeMap<String, String>) -> AppResult<()> {
    let mut sh = String::from("# Generado por Admin Tasks. Se carga desde ~/.bashrc / ~/.zshrc.\n");
    let mut envd = String::from("# Generado por Admin Tasks (entorno de la sesión gráfica).\n");
    let mut path_parts = Vec::new();
    for (k, v) in vars {
        sh.push_str(&format!("export {k}=\"{v}\"\n"));
        envd.push_str(&format!("{k}={v}\n"));
        if let Some((_, Some(sub))) = MANAGED.iter().find(|(m, _)| m == k) {
            sh.push_str(&format!("export PATH=\"${k}/{sub}:$PATH\"\n"));
            path_parts.push(format!("{v}/{sub}"));
        }
    }
    if !path_parts.is_empty() {
        envd.push_str(&format!("PATH={}:${{PATH}}\n", path_parts.join(":")));
    }
    let file = env_file()?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&file, sh)?;
    if let Some(p) = environment_d_file() {
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(p, envd)?;
    }
    Ok(())
}

/// Último `export VAR=...` no comentado en los archivos de la shell (lo que
/// tendría una terminal nueva si la integración no está activa).
pub fn shell_export(var: &str) -> Option<String> {
    let prefix = format!("export {var}=");
    [".profile", ".bash_profile", ".bashrc", ".zshrc"]
        .iter()
        .filter_map(|f| fs::read_to_string(home().join(f)).ok())
        .flat_map(|c| {
            c.lines()
                .map(str::trim)
                .filter(|l| l.starts_with(&prefix))
                .map(|l| {
                    l[prefix.len()..]
                        .trim_matches('"')
                        .trim_matches('\'')
                        .to_owned()
                })
                .collect::<Vec<_>>()
        })
        .last()
        .map(|v| v.replace("$HOME", &home().display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::valid_value;

    #[test]
    fn values() {
        assert!(valid_value("/opt/java/jdk21"));
        for bad in ["relative", "/x\"; rm -rf ~", "/x$(id)", "/x`id`", "/a\nb"] {
            assert!(!valid_value(bad), "{bad:?}");
        }
    }
}
