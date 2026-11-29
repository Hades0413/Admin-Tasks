//! Rescate de datos de un disco que falla: copia con `rsync` a otro disco sin
//! escribir nunca en el de origen, sigue aunque haya archivos ilegibles y deja
//! un informe con los que no se pudieron recuperar.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::app::jobs::{self, JobHandle};
use crate::error::{AppError, AppResult};

pub const JOB: &str = "rescue";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RescuePlan {
    pub source: String,
    pub destination: String,
    /// Espacio usado en el sistema de archivos de origen (aprox. lo que se copiará).
    pub source_used: u64,
    pub destination_free: u64,
    pub warnings: Vec<String>,
}

fn statvfs(path: &Path) -> Option<(u64, u64)> {
    use std::ffi::CString;
    let c = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: estructura inicializada a cero y ruta válida terminada en NUL.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let frsize = s.f_frsize as u64;
    let used = (s.f_blocks as u64).saturating_sub(s.f_bfree as u64) * frsize;
    let free = s.f_bavail as u64 * frsize;
    Some((used, free))
}

fn allowed_root(p: &Path) -> bool {
    let home = dirs::home_dir().unwrap_or_default();
    ["/media", "/mnt", "/run/media"]
        .iter()
        .any(|r| p.starts_with(r))
        || (p.starts_with(&home) && p != home)
}

/// Valida origen y destino y calcula si cabe.
pub fn plan(source: &str, destination: &str) -> AppResult<RescuePlan> {
    let src = fs::canonicalize(source)
        .map_err(|_| AppError::InvalidInput(format!("no existe la carpeta de origen: {source}")))?;
    if !src.is_dir() || !allowed_root(&src) {
        return Err(AppError::InvalidInput(
            "el origen debe ser una carpeta de un disco montado (/media, /mnt) o de tu carpeta personal".into(),
        ));
    }
    let dest = PathBuf::from(destination.trim());
    if !dest.is_absolute() || destination.contains("..") {
        return Err(AppError::InvalidInput(
            "el destino debe ser una ruta absoluta".into(),
        ));
    }
    // El destino puede no existir aún: se comprueba su carpeta padre.
    let parent = dest
        .ancestors()
        .find(|a| a.exists())
        .and_then(|a| fs::canonicalize(a).ok())
        .ok_or_else(|| AppError::InvalidInput("destino no válido".into()))?;
    if !allowed_root(&parent) && !allowed_root(&dest) {
        return Err(AppError::InvalidInput(
            "el destino debe estar en otro disco montado o en tu carpeta personal".into(),
        ));
    }
    // Ruta completa del destino con la parte existente ya resuelta.
    let rest = dest
        .ancestors()
        .find(|a| a.exists())
        .and_then(|a| dest.strip_prefix(a).ok())
        .unwrap_or(Path::new(""));
    let dest_full = parent.join(rest);
    if dest_full.starts_with(&src) || src.starts_with(&dest_full) {
        return Err(AppError::InvalidInput(
            "el destino no puede estar dentro del origen ni al revés".into(),
        ));
    }
    let src_dev = fs::metadata(&src)?.dev();
    let dest_dev = fs::metadata(&parent)?.dev();
    if src_dev == dest_dev {
        return Err(AppError::InvalidInput(
            "el destino está en el mismo disco que el origen: elige otro disco".into(),
        ));
    }
    let (source_used, _) = statvfs(&src).unwrap_or_default();
    let (_, destination_free) = statvfs(&parent).unwrap_or_default();
    let mut warnings = Vec::new();
    if destination_free < source_used {
        warnings.push(format!(
            "Puede que no quepa: el origen ocupa {} y en el destino quedan {} libres",
            crate::util::human_bytes(source_used),
            crate::util::human_bytes(destination_free)
        ));
    }
    Ok(RescuePlan {
        source: src.to_string_lossy().into_owned(),
        destination: dest.to_string_lossy().into_owned(),
        source_used,
        destination_free,
        warnings,
    })
}

/// Línea de progreso de `rsync --info=progress2`:
/// `  1,234,567  45%   10.50MB/s    0:01:23 (xfr#12, to-chk=100/2000)`
pub fn parse_progress(line: &str) -> Option<(u64, f64, String)> {
    let mut tok = line.split_whitespace();
    let bytes: u64 = tok.next()?.replace(',', "").parse().ok()?;
    let pct: f64 = tok.next()?.strip_suffix('%')?.parse().ok()?;
    let speed = tok.next().unwrap_or("").to_owned();
    Some((bytes, pct / 100.0, speed))
}

/// Ruta del archivo en un error de rsync (`… "ruta": Input/output error (5)`).
pub fn parse_error_path(line: &str) -> Option<String> {
    if !line.starts_with("rsync:") && !line.starts_with("ERROR") {
        return None;
    }
    let start = line.find('"')?;
    let end = line[start + 1..].find('"')? + start + 1;
    let path = &line[start + 1..end];
    let reason = line[end + 1..].trim_start_matches(':').trim();
    Some(if reason.is_empty() {
        path.to_owned()
    } else {
        format!("{path} — {reason}")
    })
}

/// Lanza el rescate en segundo plano (consultar con `jobs::status(JOB)`).
pub fn start(source: &str, destination: &str) -> AppResult<RescuePlan> {
    let plan = plan(source, destination)?;
    fs::create_dir_all(&plan.destination)?;
    let job = jobs::start(JOB, "Preparando la lista de archivos…")?;
    let p = plan.clone();
    std::thread::Builder::new()
        .name("rescue".into())
        .spawn(move || run(&job, &p))
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(plan)
}

fn run(job: &JobHandle, plan: &RescuePlan) {
    let src = format!("{}/", plan.source.trim_end_matches('/'));
    let dest = format!("{}/", plan.destination.trim_end_matches('/'));
    let child = Command::new("/usr/bin/ionice")
        .args([
            "-c2",
            "-n7",
            "/usr/bin/rsync",
            "-a",
            "--partial",
            "--info=progress2",
            "--no-inc-recursive",
            "--exclude=/lost+found",
            "--",
            &src,
            &dest,
        ])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return job.finish(false, format!("No se pudo lanzar rsync: {e}")),
    };
    // Errores (stderr) en otro hilo para no bloquear el progreso.
    let stderr = child.stderr.take();
    let job_err = job.clone();
    let errs = std::thread::spawn(move || {
        let mut failed = Vec::new();
        if let Some(e) = stderr {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                if let Some(p) = parse_error_path(&line) {
                    job_err.problem(p.clone());
                    failed.push(p);
                }
            }
        }
        failed
    });
    // Progreso: rsync separa las actualizaciones con \r.
    if let Some(mut out) = child.stdout.take() {
        let mut buf = [0u8; 4096];
        let mut acc = String::new();
        loop {
            if job.cancelled() {
                let _ = child.kill();
                break;
            }
            let n = match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            acc.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = acc.find(['\r', '\n']) {
                let line: String = acc.drain(..=i).collect();
                if let Some((bytes, pct, speed)) = parse_progress(line.trim()) {
                    job.progress(
                        Some(pct),
                        format!("{} copiados · {speed}", crate::util::human_bytes(bytes)),
                    );
                }
            }
        }
    }
    let status = child.wait();
    let failed = errs.join().unwrap_or_default();
    let code = status.ok().and_then(|s| s.code());
    let cancelled = job.cancelled();
    let report = format!(
        "Informe de rescate — Admin Tasks\nOrigen: {}\nDestino: {}\nResultado: {}\nArchivos que no se pudieron copiar: {}\n\n{}\n",
        plan.source,
        plan.destination,
        match (cancelled, code) {
            (true, _) => "cancelado".to_owned(),
            (_, Some(0)) => "completo".to_owned(),
            (_, Some(23 | 24)) => "completo con archivos ilegibles".to_owned(),
            (_, c) => format!("error de rsync ({c:?})"),
        },
        failed.len(),
        failed.join("\n")
    );
    let _ = fs::write(
        Path::new(&plan.destination).join("RESCATE-INFORME.txt"),
        report,
    );
    match (cancelled, code) {
        (true, _) => job.finish(
            false,
            "Rescate cancelado: lo copiado hasta ahora se conserva",
        ),
        (_, Some(0)) => job.finish(true, "Rescate completo: se copió todo"),
        (_, Some(23 | 24)) => job.finish(
            true,
            format!(
                "Rescate terminado: {} archivo(s) no se pudieron leer (ver RESCATE-INFORME.txt)",
                failed.len()
            ),
        ),
        (_, c) => job.finish(
            false,
            format!("rsync terminó con error ({c:?}); revisa el informe"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rsync_output() {
        let (b, p, s) =
            parse_progress("  1,234,567  45%   10.50MB/s    0:01:23 (xfr#12, to-chk=100/2000)")
                .unwrap();
        assert_eq!((b, s.as_str()), (1_234_567, "10.50MB/s"));
        assert!((p - 0.45).abs() < 1e-9);
        assert!(parse_progress("sending incremental file list").is_none());
        assert_eq!(
            parse_error_path(r#"rsync: [sender] read errors mapping "/media/x/fotos/a.jpg": Input/output error (5)"#).as_deref(),
            Some("/media/x/fotos/a.jpg — Input/output error (5)")
        );
        assert!(parse_error_path("cualquier otra cosa").is_none());
    }

    #[test]
    fn rejects_bad_destinations() {
        let home = dirs::home_dir().unwrap();
        let h = home.to_string_lossy();
        // Mismo disco que el origen
        assert!(plan(&format!("{h}/Documentos"), &format!("{h}/rescate-prueba")).is_err());
        // Rutas relativas o con ..
        assert!(plan(&format!("{h}/Documentos"), "rescate").is_err());
        assert!(plan(&format!("{h}/Documentos"), "/media/../etc").is_err());
        // Origen fuera de lo permitido
        assert!(plan("/etc", "/media/x").is_err());
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;

    #[test]
    #[ignore = "copia de verdad entre dos discos: cargo test rescues_for_real -- --ignored"]
    fn rescues_for_real() {
        let home = dirs::home_dir().unwrap();
        let src = home.join(".cache/admin-tasks-rescue-src");
        // Destino en OTRO disco: ADMIN_TASKS_RESCUE_DEST=/media/<usuario>/<disco>/prueba
        let Some(dest) = std::env::var_os("ADMIN_TASKS_RESCUE_DEST").map(std::path::PathBuf::from)
        else {
            eprintln!("define ADMIN_TASKS_RESCUE_DEST para esta prueba");
            return;
        };
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dest);
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "hola").unwrap();
        fs::write(src.join("sub/b.bin"), vec![7u8; 300_000]).unwrap();
        start(src.to_str().unwrap(), dest.to_str().unwrap()).unwrap();
        let st = loop {
            let s = jobs::status(JOB).unwrap();
            if !s.running {
                break s;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        println!("{st:?}");
        assert_eq!(st.ok, Some(true));
        assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "hola");
        assert_eq!(fs::metadata(dest.join("sub/b.bin")).unwrap().len(), 300_000);
        assert!(dest.join("RESCATE-INFORME.txt").exists());
        fs::remove_dir_all(&src).unwrap();
        fs::remove_dir_all(&dest).unwrap();
    }
}
