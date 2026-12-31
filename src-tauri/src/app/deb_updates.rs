//! Actualizaciones de apps instaladas con un `.deb` suelto (sin repositorio apt).
//!
//! Seguridad, por diseño:
//! - **Catálogo cerrado**: solo los paquetes de [`CATALOG`], cada uno con su
//!   fuente oficial fija. La interfaz solo envía nombres de paquete; ninguna URL.
//! - **Suma oficial obligatoria**: SHA-512 del `version.json` de Proton o SHA-256
//!   que GitHub calcula al subir el archivo. Sin suma no se instala.
//! - La descarga solo se acepta si termina en un dominio de la fuente oficial
//!   (tras las redirecciones), y el `.deb` debe declarar el paquete y la versión
//!   esperados antes de pasarlo al ayudante root (`apt-install-file`, que además
//!   lo simula antes de instalar).
//! - Los archivos descargados se borran al terminar, salga bien o mal.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::app::updates::{UpdateItem, UpdateSource};
use crate::error::{AppError, AppResult};
use crate::helper::TaskReport;

/// De dónde sale cada versión nueva.
#[derive(Debug, Clone, Copy)]
enum Feed {
    /// `version.json` de Proton: versiones por canal, con URL y SHA-512 de cada archivo.
    Proton(&'static str),
    /// Última release de GitHub: el `.deb` se llama `{prefix}{versión}{suffix}`.
    GitHub {
        repo: &'static str,
        prefix: &'static str,
        suffix: &'static str,
    },
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    package: &'static str,
    name: &'static str,
    feed: Feed,
}

const CATALOG: &[Entry] = &[
    Entry {
        package: "proton-mail",
        name: "Proton Mail",
        feed: Feed::Proton("https://proton.me/download/mail/linux/version.json"),
    },
    Entry {
        package: "proton-pass",
        name: "Proton Pass",
        feed: Feed::Proton("https://proton.me/download/PassDesktop/linux/x64/version.json"),
    },
    Entry {
        package: "proton-authenticator",
        name: "Proton Authenticator",
        feed: Feed::Proton("https://proton.me/download/authenticator/linux/version.json"),
    },
    Entry {
        package: "obsidian",
        name: "Obsidian",
        feed: Feed::GitHub {
            repo: "obsidianmd/obsidian-releases",
            prefix: "obsidian_",
            suffix: "_amd64.deb",
        },
    },
    Entry {
        package: "imgo",
        name: "Imgo",
        feed: Feed::GitHub {
            repo: "meowtec/imgo",
            prefix: "imgo_",
            suffix: "_amd64.deb",
        },
    },
    Entry {
        package: "admin-tasks",
        name: "Admin Tasks",
        feed: Feed::GitHub {
            repo: "Hades0413/Admin-Tasks",
            prefix: "Admin-Tasks_",
            suffix: "_amd64.deb",
        },
    },
];

/// Dominios desde los que se acepta el archivo final (tras redirecciones).
fn allowed_host(feed: Feed, host: &str) -> bool {
    match feed {
        Feed::Proton(_) => host == "proton.me",
        Feed::GitHub { .. } => matches!(
            host,
            "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
        ),
    }
}

const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// Ningún `.deb` del catálogo se acerca a esto (Proton Pass ≈ 110 MB).
const MAX_DEB_BYTES: u64 = 600 * 1024 * 1024;

/// Suma oficial del archivo.
#[derive(Debug, Clone, PartialEq)]
enum Checksum {
    Sha512(String),
    Sha256(String),
}

/// Versión publicada lista para descargar.
#[derive(Debug, Clone, PartialEq)]
struct Release {
    version: String,
    url: String,
    checksum: Option<Checksum>,
}

// ── Lectura de las fuentes (puras, con tests) ──

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ProtonFeed {
    releases: Vec<ProtonRelease>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ProtonRelease {
    category_name: Option<String>,
    version: String,
    #[serde(default)]
    file: Vec<ProtonFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ProtonFile {
    url: String,
    sha512_check_sum: Option<String>,
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Versiones estables con `.deb` (sin alfas ni accesos anticipados).
fn parse_proton(raw: &str) -> AppResult<Vec<Release>> {
    let feed: ProtonFeed =
        serde_json::from_str(raw).map_err(|e| AppError::Internal(format!("version.json: {e}")))?;
    Ok(feed
        .releases
        .into_iter()
        .filter(|r| r.category_name.as_deref() == Some("Stable"))
        .filter_map(|r| {
            let f = r.file.into_iter().find(|f| f.url.ends_with(".deb"))?;
            Some(Release {
                version: r.version,
                url: f.url,
                checksum: f
                    .sha512_check_sum
                    .map(|s| s.to_lowercase())
                    .filter(|s| is_hex(s, 128))
                    .map(Checksum::Sha512),
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct GhRelease {
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// El `.deb` de la última release estable y su SHA-256 (campo `digest` de GitHub).
fn parse_github(raw: &str, prefix: &str, suffix: &str) -> AppResult<Option<Release>> {
    let rel: GhRelease =
        serde_json::from_str(raw).map_err(|e| AppError::Internal(format!("GitHub: {e}")))?;
    if rel.draft || rel.prerelease {
        return Ok(None);
    }
    Ok(rel.assets.into_iter().find_map(|a| {
        let version = a.name.strip_prefix(prefix)?.strip_suffix(suffix)?;
        if version.is_empty()
            || !version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".+~-".contains(c))
        {
            return None;
        }
        Some(Release {
            version: version.to_owned(),
            url: a.browser_download_url,
            checksum: a
                .digest
                .as_deref()
                .and_then(|d| d.strip_prefix("sha256:"))
                .map(str::to_lowercase)
                .filter(|s| is_hex(s, 64))
                .map(Checksum::Sha256),
        })
    }))
}

// ── Sistema ──

fn client() -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .user_agent("admin-tasks")
        .https_only(true)
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> AppResult<String> {
    let resp = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("sin conexión: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Internal(format!("{url}: HTTP {}", resp.status())));
    }
    resp.text()
        .await
        .map_err(|e| AppError::Internal(e.to_string()))
}

/// Versiones instaladas de los paquetes del catálogo (los demás no se consultan).
async fn installed_versions() -> HashMap<String, String> {
    let mut args = vec![
        "-W".to_owned(),
        "-f=${Package}\t${db:Status-Abbrev}\t${Version}\n".to_owned(),
    ];
    args.extend(CATALOG.iter().map(|e| e.package.to_owned()));
    let out = Command::new("/usr/bin/dpkg-query")
        .args(&args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await;
    let Ok(out) = out else {
        return HashMap::new();
    };
    parse_installed(&String::from_utf8_lossy(&out.stdout))
}

fn parse_installed(raw: &str) -> HashMap<String, String> {
    raw.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (pkg, status, ver) = (f.next()?, f.next()?, f.next()?);
            // «ii » = instalado y configurado.
            (status.starts_with("ii") && !ver.is_empty()).then(|| (pkg.to_owned(), ver.to_owned()))
        })
        .collect()
}

/// `a < b` según las reglas de versiones de Debian.
async fn version_lt(a: &str, b: &str) -> bool {
    Command::new("/usr/bin/dpkg")
        .args(["--compare-versions", a, "lt", b])
        .stdin(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success())
}

async fn latest(client: &reqwest::Client, entry: &Entry) -> AppResult<Option<Release>> {
    match entry.feed {
        Feed::Proton(url) => {
            let mut stable = parse_proton(&fetch_text(client, url).await?)?;
            // El orden del archivo no está garantizado: la mayor versión estable.
            let mut best: Option<Release> = None;
            for r in stable.drain(..) {
                let better = match &best {
                    None => true,
                    Some(b) => version_lt(&b.version, &r.version).await,
                };
                if better {
                    best = Some(r);
                }
            }
            Ok(best)
        }
        Feed::GitHub {
            repo,
            prefix,
            suffix,
        } => {
            let url = format!("https://api.github.com/repos/{repo}/releases/latest");
            parse_github(&fetch_text(client, &url).await?, prefix, suffix)
        }
    }
}

fn entry(package: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|e| e.package == package)
}

// ── Comprobar ──

/// Fuente «Apps .deb» para Actualizaciones. Solo aparece si hay alguno instalado.
pub async fn check() -> UpdateSource {
    let mut source = UpdateSource {
        id: "deb",
        name: "Apps .deb",
        available: false,
        items: Vec::new(),
        error: None,
        can_update: true,
        needs_auth: true,
        held: Vec::new(),
        full_upgrade: Default::default(),
    };
    let installed = installed_versions().await;
    if installed.is_empty() {
        return source;
    }
    source.available = true;
    let client = match client() {
        Ok(c) => c,
        Err(e) => {
            source.error = Some(e.to_string());
            return source;
        }
    };
    let mut failed = Vec::new();
    for e in CATALOG {
        let Some(current) = installed.get(e.package) else {
            continue;
        };
        match latest(&client, e).await {
            Ok(Some(r)) if version_lt(current, &r.version).await => {
                source.items.push(UpdateItem {
                    name: e.package.to_owned(),
                    current: Some(current.clone()),
                    available: r.version,
                    security: false,
                    label: Some(e.name.to_owned()),
                    note: r.checksum.is_none().then(|| {
                        "La fuente no publica suma de verificación: actualízala a mano".to_owned()
                    }),
                    arch: String::new(),
                });
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(package = e.package, "{err}");
                failed.push(e.name);
            }
        }
    }
    if !failed.is_empty() {
        source.error = Some(format!("No se pudo consultar: {}", failed.join(", ")));
    }
    source
}

// ── Descargar, verificar e instalar ──

fn download_dir() -> AppResult<PathBuf> {
    let dir = dirs::cache_dir()
        .ok_or_else(|| AppError::Internal("sin carpeta de caché".into()))?
        .join("admin-tasks/deb-updates");
    std::fs::create_dir_all(&dir)?;
    // Solo tú: nadie más puede cambiar el archivo entre la verificación y la instalación.
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(dir)
}

async fn download(
    client: &reqwest::Client,
    entry: &Entry,
    release: &Release,
    dest: &Path,
) -> AppResult<()> {
    let mut resp = client
        .get(&release.url)
        // Los .deb grandes tardan más que una consulta.
        .timeout(Duration::from_secs(15 * 60))
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("{}: sin conexión: {e}", entry.name)))?;
    let host = resp.url().host_str().unwrap_or_default().to_owned();
    if !allowed_host(entry.feed, &host) {
        return Err(AppError::InvalidInput(format!(
            "{}: la descarga acabó en un dominio no oficial ({host}); no se instala",
            entry.name
        )));
    }
    if !resp.status().is_success() {
        return Err(AppError::Internal(format!(
            "{}: HTTP {}",
            entry.name,
            resp.status()
        )));
    }
    let mut file = tokio::fs::File::create(dest).await?;
    let mut total: u64 = 0;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| AppError::Internal(format!("{}: descarga interrumpida: {e}", entry.name)))?
    {
        total += chunk.len() as u64;
        if total > MAX_DEB_BYTES {
            return Err(AppError::InvalidInput(format!(
                "{}: archivo demasiado grande",
                entry.name
            )));
        }
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

async fn hash(program: &str, path: &Path) -> AppResult<String> {
    let out = Command::new(program)
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .await?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .filter(|_| out.status.success())
        .map(str::to_lowercase)
        .ok_or_else(|| AppError::Internal(format!("no se pudo calcular la suma ({program})")))
}

/// Lo que declara el `.deb` (`Package`, `Version`).
async fn deb_fields(path: &Path) -> AppResult<(String, String)> {
    let out = Command::new("/usr/bin/dpkg-deb")
        .arg("--field")
        .arg(path)
        .args(["Package", "Version"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .await?;
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_owned()))
            .unwrap_or_default()
    };
    Ok((field("Package:"), field("Version:")))
}

/// Descarga y comprueba una actualización; devuelve la ruta y su SHA-256.
async fn prepare(
    client: &reqwest::Client,
    dir: &Path,
    package: &str,
) -> AppResult<(PathBuf, String, &'static Entry, String)> {
    let e = entry(package)
        .ok_or_else(|| AppError::InvalidInput(format!("paquete fuera del catálogo: {package}")))?;
    // Se vuelve a consultar la fuente: nada de lo que se instala viene de la interfaz.
    let release = latest(client, e)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("{}: sin versión publicada", e.name)))?;
    let checksum = release.checksum.clone().ok_or_else(|| {
        AppError::InvalidInput(format!(
            "{}: la fuente no publica suma de verificación; no se instala automáticamente",
            e.name
        ))
    })?;
    let dest = dir.join(format!(
        "{}_{}.deb",
        e.package,
        release.version.replace(['/', ':'], "_")
    ));
    download(client, e, &release, &dest).await?;

    let (program, want) = match &checksum {
        Checksum::Sha512(s) => ("/usr/bin/sha512sum", s),
        Checksum::Sha256(s) => ("/usr/bin/sha256sum", s),
    };
    if &hash(program, &dest).await? != want {
        return Err(AppError::InvalidInput(format!(
            "{}: ¡la suma no coincide con la oficial! El archivo puede estar dañado o manipulado: no se instala",
            e.name
        )));
    }
    let (pkg, ver) = deb_fields(&dest).await?;
    if pkg != e.package || ver != release.version {
        return Err(AppError::InvalidInput(format!(
            "{}: el archivo dice ser «{pkg} {ver}», se esperaba «{} {}»; no se instala",
            e.name, e.package, release.version
        )));
    }
    let sha256 = match checksum {
        Checksum::Sha256(s) => s,
        Checksum::Sha512(_) => hash("/usr/bin/sha256sum", &dest).await?,
    };
    Ok((dest, sha256, e, release.version))
}

fn failed(package: &str, message: String) -> TaskReport {
    TaskReport {
        task: format!("deb-update:{package}"),
        ok: false,
        message,
        freed_bytes: 0,
        kept_back: 0,
        output: String::new(),
    }
}

/// Descarga, verifica e instala las actualizaciones elegidas (una sola contraseña
/// para todas) y borra los archivos descargados.
pub async fn install<F>(packages: &[String], on_report: F) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    if packages.is_empty() || packages.len() > CATALOG.len() {
        return Err(AppError::InvalidInput("selección no válida".into()));
    }
    let dir = download_dir()?;
    let result = install_in(&dir, packages, on_report).await;
    // Limpio siempre: la carpeta solo contiene lo descargado aquí.
    let _ = std::fs::remove_dir_all(&dir);
    crate::app::updates::invalidate_cache();
    result
}

async fn install_in<F>(dir: &Path, packages: &[String], on_report: F) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    let client = client()?;
    let mut reports = Vec::new();
    let mut tasks = Vec::new();
    let mut names = Vec::new();
    for p in packages {
        match prepare(&client, dir, p).await {
            Ok((path, sha256, e, version)) => {
                let path_s = path.display().to_string();
                match tokio::task::spawn_blocking(move || {
                    crate::app::packages::deb_task(&path_s, Some(&sha256))
                })
                .await
                .map_err(|e| AppError::Internal(e.to_string()))?
                {
                    Ok(task) => {
                        tasks.push(task);
                        names.push(format!("{} {version}", e.name));
                    }
                    Err(err) => reports.push(failed(p, err.to_string())),
                }
            }
            Err(err) => reports.push(failed(p, err.to_string())),
        }
    }
    if !tasks.is_empty() {
        tracing::info!(?names, "actualización de .deb");
        let mut done = crate::infra::privileged::run_root_tasks(&tasks, on_report).await?;
        for (r, name) in done.iter_mut().zip(&names) {
            if r.ok {
                r.message = format!("{name} instalado");
            }
        }
        reports.extend(done);
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proton_feed_keeps_only_stable_debs_with_valid_sums() {
        let sum = "a".repeat(128);
        let raw = format!(
            r#"{{"Releases":[
            {{"CategoryName":"Stable","Version":"1.17.0","File":[
                {{"Identifier":".deb","Url":"https://proton.me/download/mail/linux/1.17.0/a.deb","Sha512CheckSum":"{sum}"}},
                {{"Identifier":".rpm","Url":"https://proton.me/x.rpm","Sha512CheckSum":"{sum}"}}]}},
            {{"CategoryName":"Alpha","Version":"1.18.0","File":[{{"Url":"https://proton.me/b.deb","Sha512CheckSum":"{sum}"}}]}},
            {{"CategoryName":"Stable","Version":"1.16.0","File":[{{"Url":"https://proton.me/c.deb","Sha512CheckSum":"corta"}}]}}
            ]}}"#
        );
        let r = parse_proton(&raw).unwrap();
        assert_eq!(r.len(), 2, "sin la alfa");
        assert_eq!(r[0].version, "1.17.0");
        assert!(r[0].url.ends_with("a.deb"));
        assert_eq!(r[0].checksum, Some(Checksum::Sha512(sum)));
        assert_eq!(r[1].checksum, None, "suma mal formada = sin suma");
    }

    #[test]
    fn github_release_picks_the_deb_and_its_digest() {
        let sum = "b".repeat(64);
        let raw = format!(
            r#"{{"tag_name":"v1.16.2","draft":false,"prerelease":false,"assets":[
            {{"name":"Obsidian-1.16.2.AppImage","browser_download_url":"https://github.com/x/a","digest":null}},
            {{"name":"obsidian_1.16.2_amd64.deb","browser_download_url":"https://github.com/x/b","digest":"sha256:{sum}"}}]}}"#
        );
        let r = parse_github(&raw, "obsidian_", "_amd64.deb")
            .unwrap()
            .unwrap();
        assert_eq!(r.version, "1.16.2");
        assert_eq!(r.checksum, Some(Checksum::Sha256(sum)));

        let pre = r#"{"prerelease":true,"assets":[{"name":"obsidian_2.0.0_amd64.deb","browser_download_url":"https://github.com/x","digest":null}]}"#;
        assert_eq!(parse_github(pre, "obsidian_", "_amd64.deb").unwrap(), None);

        let odd = r#"{"assets":[{"name":"obsidian_1.0;rm_amd64.deb","browser_download_url":"https://github.com/x","digest":null}]}"#;
        assert_eq!(parse_github(odd, "obsidian_", "_amd64.deb").unwrap(), None);
    }

    #[test]
    fn installed_only_counts_configured_packages() {
        let m = parse_installed("proton-mail\tii \t1.17.0\nimgo\trc \t1.0\nobsidian\tii \t\n");
        assert_eq!(m.len(), 1);
        assert_eq!(m["proton-mail"], "1.17.0");
    }

    #[test]
    fn downloads_only_from_official_hosts() {
        let gh = entry("obsidian").unwrap().feed;
        let pm = entry("proton-mail").unwrap().feed;
        assert!(allowed_host(gh, "release-assets.githubusercontent.com"));
        assert!(!allowed_host(gh, "proton.me"));
        assert!(allowed_host(pm, "proton.me"));
        assert!(!allowed_host(pm, "proton.me.evil.com"));
        assert!(entry("cualquier-cosa").is_none());
    }

    #[tokio::test]
    async fn debian_version_order() {
        assert!(version_lt("1.9.0", "1.10.0").await);
        assert!(version_lt("1.0.4", "1.0.5").await);
        assert!(!version_lt("1.0.5", "1.0.5").await);
    }

    /// Con red: las fuentes reales responden y tienen suma.
    #[tokio::test]
    #[ignore = "usa la red"]
    async fn real_feeds_have_checksums() {
        let c = client().unwrap();
        for e in CATALOG {
            let r = latest(&c, e).await.unwrap().expect(e.name);
            println!(
                "{:<22} {:<10} {:?}",
                e.package,
                r.version,
                r.checksum.as_ref().map(|_| "suma")
            );
            assert!(r.checksum.is_some(), "{}", e.name);
        }
    }

    /// Con red: descarga y verifica de verdad (suma oficial, paquete y versión
    /// declarados) sin instalar nada; la carpeta temporal se borra.
    #[tokio::test]
    #[ignore = "usa la red y descarga ~18 MB"]
    async fn real_download_is_verified() {
        let c = client().unwrap();
        // En la misma carpeta que usa la app (~/.cache): el ayudante solo acepta /home/….
        let dir = download_dir().unwrap();
        let res = prepare(&c, &dir, "proton-authenticator").await;
        let checked = res
            .as_ref()
            .map_err(ToString::to_string)
            .map(|(path, sha256, _, _)| {
                let task =
                    crate::app::packages::deb_task(&path.display().to_string(), Some(sha256));
                // Con el archivo aún en disco, como en la app.
                let accepted = task
                    .as_ref()
                    .is_ok_and(|t| crate::helper::RootTask::parse(t).is_ok());
                (task, accepted)
            });
        let _ = std::fs::remove_dir_all(&dir);
        let (path, sha256, e, version) = res.unwrap();
        println!("{} {version} verificado: {}", e.name, path.display());
        assert!(is_hex(&sha256, 64));
        // La tarea que se enviaría al ayudante root, y que este la acepta.
        let (task, accepted) = checked.unwrap();
        let task = task.unwrap();
        println!("tarea para el ayudante: {task} (aceptada: {accepted})");
        assert!(accepted, "{task}");
        assert!(prepare(&c, &dir, "../../etc/passwd").await.is_err());
    }
}
