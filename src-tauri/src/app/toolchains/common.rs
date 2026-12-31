//! Utilidades compartidas: tamaños, borrado seguro y ejecución de CLIs de usuario.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::error::{AppError, AppResult};
use crate::helper::fs_clean;

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn dir_size(path: &Path) -> u64 {
    fs_clean::delete_older_than(path, None, &[], true).bytes
}

/// Subdirectorios reales (no enlaces) de `dir`.
pub fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Borra un directorio de versión solo si está dentro de `root`, no es un
/// enlace simbólico y no es la propia raíz. Devuelve los bytes liberados.
pub fn remove_version_dir(path: &Path, root: &Path) -> AppResult<u64> {
    let meta =
        fs::symlink_metadata(path).map_err(|_| AppError::NotFound(path.display().to_string()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(AppError::InvalidInput(
            "no es un directorio de versión".into(),
        ));
    }
    let canon = fs::canonicalize(path)?;
    let root = fs::canonicalize(root)?;
    if canon == root || !canon.starts_with(&root) {
        return Err(AppError::InvalidInput(
            "ruta fuera de la carpeta de versiones".into(),
        ));
    }
    let size = dir_size(&canon);
    fs::remove_dir_all(&canon)?;
    Ok(size)
}

/// Versión de herramienta: dígitos, puntos, guiones, letras y `/` y `*` (para `lts/*`).
pub fn validate_version(v: &str) -> AppResult<()> {
    let ok = !v.is_empty()
        && v.len() <= 64
        && !v.starts_with('-')
        && !v.contains("..")
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/*+".contains(c));
    if ok {
        Ok(())
    } else {
        Err(AppError::InvalidInput(format!("versión no válida: {v:?}")))
    }
}

pub struct CmdOutput {
    pub success: bool,
    pub output: String,
}

/// Ejecuta un programa de usuario con argumentos fijos y tiempo máximo.
pub async fn run(program: &Path, args: &[&str], timeout: Duration) -> AppResult<CmdOutput> {
    run_with(program, args, timeout, false, false).await
}

/// Como [`run`], pero el programa corre con prioridad baja de CPU (nice 10) y
/// de disco (clase «idle»): para comprobaciones automáticas que nadie espera,
/// así nunca le quitan recursos a lo que estés haciendo.
pub async fn run_low_priority(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> AppResult<CmdOutput> {
    run_with(program, args, timeout, true, false).await
}

/// Para salidas que se van a interpretar: en inglés (`LC_ALL=C`) y completas
/// (sin quedarse solo con la cola). Opcionalmente a prioridad baja.
pub async fn run_parseable(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    low_priority: bool,
) -> AppResult<CmdOutput> {
    run_with(program, args, timeout, low_priority, true).await
}

async fn run_with(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    low_priority: bool,
    parseable: bool,
) -> AppResult<CmdOutput> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if parseable {
        cmd.env("LC_ALL", "C");
    }
    if low_priority {
        // SAFETY: entre fork y exec solo se hacen dos llamadas al sistema sin
        // memoria compartida (seguras en señal); si fallan, se sigue sin bajar
        // la prioridad, que no es motivo para no comprobar.
        unsafe {
            cmd.pre_exec(|| {
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                // ioprio_set(IOPRIO_WHO_PROCESS, este proceso, clase IDLE)
                libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
                Ok(())
            });
        }
    }
    let out = tokio::time::timeout(timeout, cmd.output())
        .await
        .map_err(|_| AppError::Timeout(format!("{} tardó demasiado", program.display())))??;
    let mut output = String::from_utf8_lossy(&out.stdout).into_owned();
    output.push_str(&String::from_utf8_lossy(&out.stderr));
    let output = strip_ansi(&output);
    let tail: String = if !parseable && output.len() > 12_000 {
        output[output.len() - 12_000..].to_owned()
    } else {
        output
    };
    Ok(CmdOutput {
        success: out.status.success(),
        output: tail.trim().to_owned(),
    })
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Primera versión numérica de un texto (`openjdk 17.0.2` → `17.0.2`).
pub fn first_version(s: &str) -> Option<String> {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|t| t.contains('.') && t.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(|t| t.trim_end_matches('.').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        for ok in [
            "22",
            "v20.11.1",
            "lts/*",
            "lts/iron",
            "1.85.0",
            "stable",
            "nightly-2026-01-01",
            "8.3",
        ] {
            assert!(validate_version(ok).is_ok(), "{ok}");
        }
        for bad in ["", "--force", "../x", "1;rm", "a b", "$(id)"] {
            assert!(validate_version(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn version_extraction() {
        assert_eq!(
            first_version("openjdk 17.0.19 2026-01-01").as_deref(),
            Some("17.0.19")
        );
        assert_eq!(
            first_version("rustc 1.100.0 (abc 2026-11-09)").as_deref(),
            Some("1.100.0")
        );
        assert_eq!(strip_ansi("\u{1b}[32mok\u{1b}[0m"), "ok");
    }

    #[test]
    fn refuses_paths_outside_root() {
        let base = std::env::temp_dir().join(format!("at-tc-{}", std::process::id()));
        let root = base.join("root");
        fs::create_dir_all(root.join("v1")).unwrap();
        fs::create_dir_all(base.join("other")).unwrap();
        assert!(remove_version_dir(&base.join("other"), &root).is_err());
        assert!(remove_version_dir(&root, &root).is_err());
        assert!(remove_version_dir(&root.join("v1"), &root).is_ok());
        fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn low_priority_lowers_cpu_and_disk_priority() {
        // `nice` sin argumentos imprime su prioridad; `ionice`, su clase de E/S.
        let cpu = run_low_priority(Path::new("/usr/bin/nice"), &[], Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(cpu.output, "10");
        let io = run_low_priority(Path::new("/usr/bin/ionice"), &[], Duration::from_secs(5))
            .await
            .unwrap();
        assert!(io.output.starts_with("idle"), "{}", io.output);
        let normal = run(Path::new("/usr/bin/nice"), &[], Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(normal.output, "0");
    }
}
