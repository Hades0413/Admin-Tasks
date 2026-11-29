//! Lectura del journal de systemd con `journalctl` (argumentos fijos, sin shell).
//!
//! El usuario de escritorio de Ubuntu pertenece al grupo `adm`, que permite
//! leer el journal del sistema sin privilegios adicionales.

use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::domain::service::ServiceScope;
use crate::error::{AppError, AppResult};
use crate::infra::systemd::UnitName;

const MAX_LINES: u32 = 2000;
const TIMEOUT: Duration = Duration::from_secs(15);

async fn journalctl(args: &[&str]) -> AppResult<Vec<String>> {
    let output = tokio::time::timeout(
        TIMEOUT,
        Command::new("journalctl")
            .args(args)
            .env("LC_ALL", "C.UTF-8")
            .env("SYSTEMD_COLORS", "0")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| AppError::Timeout("journalctl no respondió".into()))??;

    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if lines.is_empty() && !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::PermissionDenied(format!(
            "journalctl: {}",
            err.trim()
        )));
    }
    Ok(lines)
}

/// Últimas líneas del log de una unidad.
pub async fn unit_logs(scope: ServiceScope, unit: &UnitName, lines: u32) -> AppResult<Vec<String>> {
    let n = lines.clamp(1, MAX_LINES).to_string();
    let mut args = vec!["--no-pager", "-q", "-o", "short-iso", "-n", n.as_str()];
    if scope == ServiceScope::User {
        args.extend(["--user-unit", unit.as_str()]);
    } else {
        args.extend(["-u", unit.as_str()]);
    }
    journalctl(&args).await
}

/// Errores del kernel del arranque actual (E/S, sistema de archivos, NVMe…).
pub async fn kernel_errors() -> AppResult<Vec<String>> {
    journalctl(&[
        "--no-pager",
        "-q",
        "-k",
        "-b",
        "-p",
        "err",
        "-o",
        "short-iso",
        "-n",
        "200",
    ])
    .await
}
