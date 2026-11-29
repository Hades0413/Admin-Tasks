//! Llavero cifrado del escritorio (Secret Service) mediante `secret-tool`.
//! Los secretos se pasan por stdin: nunca aparecen en la línea de comandos.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{AppError, AppResult};

pub const SECRET_TOOL: &str = "/usr/bin/secret-tool";

fn attr_args<'a>(attrs: &'a [(&'a str, &'a str)]) -> impl Iterator<Item = &'a str> {
    attrs.iter().flat_map(|(k, v)| [*k, *v])
}

/// Guarda (o sustituye) un secreto identificado por sus atributos.
pub fn store(label: &str, attrs: &[(&str, &str)], secret: &str) -> AppResult<()> {
    if !Path::new(SECRET_TOOL).exists() {
        return Err(AppError::NotFound(
            "secret-tool (instala libsecret-tools)".into(),
        ));
    }
    let mut child = Command::new(SECRET_TOOL)
        .arg("store")
        .arg(format!("--label={label}"))
        .args(attr_args(attrs))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or_else(|| AppError::Internal("sin stdin".into()))?
        .write_all(secret.as_bytes())?;
    let out = child.wait_with_output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(AppError::Internal(format!(
            "el llavero rechazó el secreto: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

/// Secreto guardado con esos atributos (`None` si no existe o el llavero está cerrado).
pub fn lookup(attrs: &[(&str, &str)]) -> Option<String> {
    let out = Command::new(SECRET_TOOL)
        .arg("lookup")
        .args(attr_args(attrs))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let secret = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !secret.is_empty()).then_some(secret)
}

pub fn clear(attrs: &[(&str, &str)]) -> AppResult<()> {
    Command::new(SECRET_TOOL)
        .arg("clear")
        .args(attr_args(attrs))
        .stdin(Stdio::null())
        .status()?;
    Ok(())
}
