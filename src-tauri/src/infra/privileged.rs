//! Lanzador del helper privilegiado mediante `pkexec`.
//!
//! La app nunca se ejecuta como root: pide a polkit que ejecute el propio
//! binario en modo `--helper` con una lista de tareas ya validada aquí.

use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::error::{AppError, AppResult};
use crate::helper::{HELPER_FLAG, RootTask, TaskReport};

/// Códigos de salida de pkexec: 126 = diálogo cancelado / no autorizado, 127 = sin agente.
const PKEXEC_DISMISSED: i32 = 126;
const PKEXEC_NOT_AUTHORIZED: i32 = 127;

pub async fn run_root_tasks<F>(task_ids: &[String], mut on_report: F) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    if task_ids.is_empty() {
        return Ok(Vec::new());
    }
    // Validación previa: la misma lista cerrada que aplicará el helper.
    let tasks: Vec<RootTask> = task_ids
        .iter()
        .map(|t| {
            RootTask::parse(t)
                .map_err(|bad| AppError::InvalidInput(format!("tarea no permitida: {bad}")))
        })
        .collect::<AppResult<_>>()?;
    let ids: Vec<String> = tasks.iter().map(RootTask::id).collect();
    let spec = ids.join(",");
    // Estado previo para saber qué se podrá deshacer (antes de cambiar nada).
    let undos = {
        let ids = ids.clone();
        tokio::task::spawn_blocking(move || crate::app::action_log::plan_root(&ids))
            .await
            .unwrap_or_default()
    };

    let exe = std::env::current_exe()
        .map_err(|e| AppError::Internal(format!("ruta del ejecutable: {e}")))?;
    let mut child = Command::new("pkexec")
        .arg(exe)
        .arg(HELPER_FLAG)
        .arg(spec)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| AppError::Internal(format!("no se pudo lanzar pkexec: {e}")))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::Internal("sin salida del helper".into()))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut reports = Vec::new();
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str::<TaskReport>(&line) {
            Ok(report) => {
                on_report(&report);
                reports.push(report);
            }
            Err(_) => tracing::debug!("salida no reconocida del helper: {line}"),
        }
    }

    let status = child.wait().await?;
    {
        let reports = reports.clone();
        let _ = tokio::task::spawn_blocking(move || {
            crate::app::action_log::record_root(&ids, &undos, &reports)
        })
        .await;
    }
    if reports.is_empty() {
        return Err(match status.code() {
            Some(PKEXEC_DISMISSED | PKEXEC_NOT_AUTHORIZED) => AppError::AuthRejected,
            _ => {
                let mut err = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    use tokio::io::AsyncReadExt;
                    let _ = stderr.read_to_string(&mut err).await;
                }
                AppError::Internal(format!("el helper no devolvió resultados: {}", err.trim()))
            }
        });
    }
    Ok(reports)
}
