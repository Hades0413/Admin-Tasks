//! Helper privilegiado.
//!
//! Es el **único** código que se ejecuta como root. La app lo lanza con
//! `pkexec <ruta-de-admin-tasks> --helper tarea1,tarea2,…`; polkit pide la
//! contraseña una sola vez por lote.
//!
//! Garantías de seguridad:
//! - Solo acepta identificadores de una lista cerrada ([`RootTask`]); cualquier
//!   otro argumento hace que termine sin hacer nada.
//! - Nunca usa una shell: cada tarea ejecuta un programa con argumentos fijos.
//! - Entorno limpio (`PATH` fijo, `LC_ALL=C`, `DEBIAN_FRONTEND=noninteractive`),
//!   `stdin` cerrado y tiempo máximo por tarea.
//! - El borrado de archivos (`/tmp`, volcados…) se hace en Rust, sin seguir
//!   enlaces simbólicos ni cruzar sistemas de archivos.
//!
//! Protocolo: una línea JSON por tarea en stdout ([`TaskReport`]).

pub(crate) mod fs_clean;
mod process;
mod tasks;

use serde::{Deserialize, Serialize};

pub use tasks::{PROTECTED_PACKAGES, RootTask};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReport {
    pub task: String,
    pub ok: bool,
    pub message: String,
    pub freed_bytes: u64,
    /// Últimas líneas de salida del programa (para el visor de detalles).
    pub output: String,
    /// Paquetes de apt que siguen retenidos tras actualizar el sistema.
    #[serde(default)]
    pub kept_back: u32,
}

pub const HELPER_FLAG: &str = "--helper";

/// Punto de entrada cuando el binario se invoca como helper. Devuelve el código de salida.
pub fn main(args: &[String]) -> i32 {
    // SAFETY: geteuid no tiene precondiciones.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("el helper debe ejecutarse como root mediante pkexec");
        return 126;
    }
    let [spec] = args else {
        eprintln!("uso: admin-tasks --helper tarea1,tarea2");
        return 2;
    };
    let tasks: Vec<RootTask> = match spec
        .split(',')
        .map(RootTask::parse)
        .collect::<Result<_, _>>()
    {
        Ok(t) => t,
        Err(bad) => {
            eprintln!("tarea no permitida: {bad}");
            return 2;
        }
    };
    if tasks.is_empty() || tasks.len() > 32 {
        return 2;
    }

    let mut failures = 0;
    for task in tasks {
        let report = task.run();
        if !report.ok {
            failures += 1;
        }
        match serde_json::to_string(&report) {
            Ok(line) => println!("{line}"),
            Err(err) => eprintln!("{err}"),
        }
    }
    i32::from(failures > 0)
}
