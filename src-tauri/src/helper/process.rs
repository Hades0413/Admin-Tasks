//! Ejecución de programas con argumentos fijos, entorno limpio y tiempo máximo.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const SAFE_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const MAX_OUTPUT: usize = 16 * 1024;

pub struct Outcome {
    pub success: bool,
    pub output: String,
}

/// Lanza `program args…` sin shell. Devuelve éxito y la cola de la salida combinada.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> Outcome {
    let out = run_full(program, args, timeout);
    Outcome {
        success: out.success,
        output: tail(&out.output),
    }
}

/// Como [`run`], con la salida completa: para interpretarla antes de recortarla.
pub fn run_full(program: &str, args: &[&str], timeout: Duration) -> Outcome {
    let child = Command::new(program)
        .args(args)
        .env_clear()
        .env("PATH", SAFE_PATH)
        .env("LC_ALL", "C")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("NEEDRESTART_MODE", "a")
        .env("APT_LISTCHANGES_FRONTEND", "none")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let mut child = match child {
        Ok(c) => c,
        Err(err) => {
            return Outcome {
                success: false,
                output: format!("no se pudo ejecutar {program}: {err}"),
            };
        }
    };

    // Se leen ambas tuberías en hilos para que un programa verboso no se bloquee.
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_reader = thread::spawn(move || read_all(out_pipe.as_mut()));
    let err_reader = thread::spawn(move || read_all(err_pipe.as_mut()));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(_) => break None,
        }
    };

    let mut output = out_reader.join().unwrap_or_default();
    output.push_str(&err_reader.join().unwrap_or_default());
    if status.is_none() {
        output.push_str(&format!("\n[tiempo agotado tras {} s]", timeout.as_secs()));
    }
    Outcome {
        success: status.is_some_and(|s| s.success()),
        output,
    }
}

fn read_all<R: Read>(pipe: Option<&mut R>) -> String {
    let mut buf = Vec::new();
    if let Some(p) = pipe {
        let _ = p.read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

pub fn tail(s: &str) -> String {
    if s.len() <= MAX_OUTPUT {
        return s.trim().to_owned();
    }
    let mut start = s.len() - MAX_OUTPUT;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", s[start..].trim())
}

pub fn exists(program: &str) -> bool {
    SAFE_PATH
        .split(':')
        .any(|dir| std::path::Path::new(dir).join(program).is_file())
}

/// Espacio libre (bytes) del sistema de archivos que contiene `path`.
pub fn free_bytes(path: &str) -> u64 {
    let Ok(c) = std::ffi::CString::new(path) else {
        return 0;
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` es una cadena C válida y `st` un búfer del tamaño correcto.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0 {
        st.f_bavail as u64 * st.f_frsize as u64
    } else {
        0
    }
}
