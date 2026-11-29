//! Escaneo de vulnerabilidades de imágenes Docker con Trivy.
//!
//! Usa el binario `trivy` si está instalado; si no, la imagen oficial
//! `aquasec/trivy` mediante el CLI de Docker. En ambos casos con argumentos
//! fijos (sin shell) y el nombre de imagen validado.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use tokio::process::Command;

use crate::error::{AppError, AppResult};

const TIMEOUT: Duration = Duration::from_secs(15 * 60);
const TRIVY_IMAGE: &str = "aquasec/trivy:latest";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Vulnerability {
    pub id: String,
    pub package: String,
    pub installed: String,
    pub fixed: Option<String>,
    pub severity: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageScan {
    pub image: String,
    pub ok: bool,
    pub error: Option<String>,
    pub critical: usize,
    pub high: usize,
    pub fixable: usize,
    pub top: Vec<Vulnerability>,
}

fn validate_image(image: &str) -> AppResult<()> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"^[a-z0-9][a-z0-9._/:@-]{0,254}$").expect("regex válida"));
    if re.is_match(image) && !image.contains("..") {
        Ok(())
    } else {
        Err(AppError::InvalidInput(format!(
            "nombre de imagen no válido: {image}"
        )))
    }
}

fn has_binary(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
        .unwrap_or(false)
}

/// Qué motor se usará: "trivy", "docker" o None.
pub fn engine() -> Option<&'static str> {
    if has_binary("trivy") {
        Some("trivy")
    } else if has_binary("docker") {
        Some("docker")
    } else {
        None
    }
}

pub async fn scan_image(image: &str) -> ImageScan {
    match run(image).await {
        Ok(json) => summarize(image, &json),
        Err(e) => ImageScan {
            image: image.into(),
            ok: false,
            error: Some(e.to_string()),
            critical: 0,
            high: 0,
            fixable: 0,
            top: vec![],
        },
    }
}

async fn run(image: &str) -> AppResult<String> {
    validate_image(image)?;
    let trivy_args = [
        "image",
        "--quiet",
        "--format",
        "json",
        "--scanners",
        "vuln",
        "--severity",
        "HIGH,CRITICAL",
        image,
    ];
    let mut cmd = match engine() {
        Some("trivy") => {
            let mut c = Command::new("trivy");
            c.args(trivy_args);
            c
        }
        Some(_) => {
            let mut c = Command::new("docker");
            c.args([
                "run",
                "--rm",
                "-v",
                "/var/run/docker.sock:/var/run/docker.sock:ro",
                "-v",
                "admin-tasks-trivy-cache:/root/.cache/",
                TRIVY_IMAGE,
            ]);
            c.args(trivy_args);
            c
        }
        None => {
            return Err(AppError::NotFound(
                "ni trivy ni docker están disponibles".into(),
            ));
        }
    };
    let out = tokio::time::timeout(
        TIMEOUT,
        cmd.stdin(Stdio::null()).kill_on_drop(true).output(),
    )
    .await
    .map_err(|_| AppError::Timeout("trivy tardó demasiado".into()))??;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !stdout.trim_start().starts_with('{') {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(AppError::Internal(
            err.lines().last().unwrap_or("trivy falló").to_owned(),
        ));
    }
    Ok(stdout)
}

fn summarize(image: &str, json: &str) -> ImageScan {
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    let mut unique: BTreeMap<String, Vulnerability> = BTreeMap::new();
    for result in v
        .get("Results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for vuln in result
            .get("Vulnerabilities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let s = |k: &str| {
                vuln.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let id = s("VulnerabilityID");
            let key = format!("{id}|{}", s("PkgName"));
            unique.entry(key).or_insert_with(|| Vulnerability {
                package: s("PkgName"),
                installed: s("InstalledVersion"),
                fixed: Some(s("FixedVersion")).filter(|f| !f.is_empty()),
                severity: s("Severity"),
                title: s("Title"),
                id,
            });
        }
    }
    let all: Vec<Vulnerability> = unique.into_values().collect();
    let critical = all.iter().filter(|v| v.severity == "CRITICAL").count();
    let high = all.iter().filter(|v| v.severity == "HIGH").count();
    let fixable = all.iter().filter(|v| v.fixed.is_some()).count();
    let mut top = all;
    top.sort_by_key(|v| (v.severity != "CRITICAL", v.fixed.is_none()));
    top.truncate(8);
    ImageScan {
        image: image.into(),
        ok: true,
        error: None,
        critical,
        high,
        fixable,
        top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_names() {
        assert!(validate_image("prom/node-exporter:v1.9.1").is_ok());
        assert!(validate_image("ghcr.io/home-assistant/home-assistant:2026.11.2").is_ok());
        for bad in ["--privileged", "a b", "x;rm", "../x", ""] {
            assert!(validate_image(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn summary_counts() {
        let json = r#"{"Results":[{"Vulnerabilities":[
            {"VulnerabilityID":"CVE-1","PkgName":"openssl","InstalledVersion":"1","FixedVersion":"2","Severity":"CRITICAL","Title":"x"},
            {"VulnerabilityID":"CVE-1","PkgName":"openssl","InstalledVersion":"1","FixedVersion":"2","Severity":"CRITICAL","Title":"x"},
            {"VulnerabilityID":"CVE-2","PkgName":"zlib","InstalledVersion":"1","FixedVersion":"","Severity":"HIGH","Title":"y"}]}]}"#;
        let s = summarize("img", json);
        assert_eq!((s.critical, s.high, s.fixable), (1, 1, 1));
        assert_eq!(s.top[0].id, "CVE-1");
    }
}
