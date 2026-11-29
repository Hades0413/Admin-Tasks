//! Identidad del desarrollador: agente SSH en uso (y agentes que compiten),
//! claves cargadas, claves en ~/.ssh (¿tienen passphrase?), firma de commits,
//! sesión de GitHub CLI y credenciales guardadas en texto plano.
//!
//! Solo lee: nunca muestra secretos, solo dónde están.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub socket: Option<String>,
    /// openssh, gnome-keyring, gcr, gpg o desconocido
    pub kind: String,
    pub reachable: bool,
    /// Huellas de las claves cargadas en el agente.
    pub loaded_keys: Vec<String>,
    /// Otros agentes SSH en marcha que podrían competir por SSH_AUTH_SOCK.
    pub competing: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKey {
    pub file: String,
    pub kind: String,
    pub fingerprint: String,
    pub comment: String,
    pub has_passphrase: Option<bool>,
    pub permissions_ok: bool,
    pub loaded: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSigning {
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub format: Option<String>,
    pub signing_key: Option<String>,
    pub commits_signed: bool,
    pub allowed_signers: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaintextSecret {
    pub path: String,
    pub what: String,
    pub advice: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityReport {
    pub agent: AgentInfo,
    pub keys: Vec<SshKey>,
    pub git: GitSigning,
    /// "keyring", "plaintext" o None si no hay sesión.
    pub gh_storage: Option<String>,
    pub gh_user: Option<String>,
    pub plaintext: Vec<PlaintextSecret>,
    /// Avisos resumidos (para el panel de Inicio).
    pub warnings: Vec<String>,
}

fn run(program: &str, args: &[&str], env: &[(&str, &str)]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).env("LC_ALL", "C");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some(text)
}

fn agent_kind(socket: &str) -> &'static str {
    if socket.contains("/gnupg/") {
        "gpg"
    } else if socket.contains("/gcr/") {
        "gcr"
    } else if socket.contains("/keyring/") {
        "gnome-keyring"
    } else if socket.contains("ssh-agent") || socket.contains("openssh") || socket.contains("/ssh-")
    {
        "openssh"
    } else {
        "desconocido"
    }
}

/// `256 SHA256:abc… comentario (ED25519)` → huellas.
fn parse_fingerprints(raw: &str) -> Vec<String> {
    raw.lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .filter(|f| f.starts_with("SHA256:"))
        .map(str::to_owned)
        .collect()
}

fn agent(home: &Path) -> AgentInfo {
    let socket = std::env::var("SSH_AUTH_SOCK")
        .ok()
        .filter(|s| !s.is_empty());
    let kind = socket.as_deref().map_or("ninguno", agent_kind).to_owned();
    let listing = socket
        .as_deref()
        .and_then(|s| run("/usr/bin/ssh-add", &["-l"], &[("SSH_AUTH_SOCK", s)]));
    let reachable = listing
        .as_deref()
        .is_some_and(|l| !l.contains("Could not open") && !l.contains("Error connecting"));
    let loaded_keys = listing
        .as_deref()
        .map(parse_fingerprints)
        .unwrap_or_default();
    // Agentes en marcha del propio usuario
    let uid = unsafe { libc::getuid() };
    let mut competing: Vec<String> = Vec::new();
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if std::os::unix::fs::MetadataExt::uid(&meta) != uid {
            continue;
        }
        let comm = fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        let comm = comm.trim();
        let label = match comm {
            "ssh-agent" => Some("ssh-agent"),
            "gcr-ssh-agent" => Some("gcr-ssh-agent"),
            "gpg-agent" => {
                // gpg-agent solo compite si su socket SSH existe
                let rt = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
                Path::new(&rt)
                    .join("gnupg/S.gpg-agent.ssh")
                    .exists()
                    .then_some("gpg-agent (SSH)")
            }
            _ => None,
        };
        if let Some(l) = label
            && !competing.iter().any(|c| c == l)
        {
            competing.push(l.to_owned());
        }
    }
    // El propio agente activo no compite consigo mismo
    let own = match kind.as_str() {
        "openssh" => "ssh-agent",
        "gcr" => "gcr-ssh-agent",
        "gpg" => "gpg-agent (SSH)",
        _ => "",
    };
    if let Some(i) = competing.iter().position(|c| c == own) {
        competing.remove(i);
    }
    let _ = home;
    AgentInfo {
        socket,
        kind,
        reachable,
        loaded_keys,
        competing,
    }
}

fn keys(home: &Path, loaded: &[String]) -> Vec<SshKey> {
    let dir = home.join(".ssh");
    let mut out = Vec::new();
    for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let pubp = e.path();
        if pubp.extension().is_none_or(|x| x != "pub") {
            continue;
        }
        let private = pubp.with_extension("");
        let Some(info) = run(
            "/usr/bin/ssh-keygen",
            &["-lf", &pubp.display().to_string()],
            &[],
        ) else {
            continue;
        };
        let parts: Vec<&str> = info.split_whitespace().collect();
        let (Some(fp), Some(kind)) = (parts.get(1), parts.last()) else {
            continue;
        };
        let comment = parts
            .get(2..parts.len().saturating_sub(1))
            .map(|c| c.join(" "))
            .unwrap_or_default();
        let has_passphrase = private.is_file().then(|| {
            // Con passphrase vacía falla si la clave está protegida
            run(
                "/usr/bin/ssh-keygen",
                &["-y", "-P", "", "-f", &private.display().to_string()],
                &[],
            )
            .is_some_and(|o| o.contains("incorrect passphrase") || o.contains("passphrase"))
        });
        let permissions_ok = fs::metadata(&private)
            .map(|m| m.permissions().mode() & 0o077 == 0)
            .unwrap_or(true);
        out.push(SshKey {
            file: pubp.display().to_string(),
            kind: kind.trim_matches(|c| c == '(' || c == ')').to_owned(),
            fingerprint: (*fp).to_owned(),
            comment,
            has_passphrase,
            permissions_ok,
            loaded: loaded.iter().any(|l| l == fp),
        });
    }
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

fn git_get(key: &str) -> Option<String> {
    run("/usr/bin/git", &["config", "--global", "--get", key], &[])
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.starts_with("error"))
}

fn git_signing() -> GitSigning {
    let allowed = git_get("gpg.ssh.allowedSignersFile");
    GitSigning {
        user_name: git_get("user.name"),
        user_email: git_get("user.email"),
        format: git_get("gpg.format"),
        signing_key: git_get("user.signingkey"),
        commits_signed: git_get("commit.gpgsign").as_deref() == Some("true"),
        allowed_signers: allowed.is_some(),
    }
}

fn gh_status() -> (Option<String>, Option<String>) {
    let Some(out) = run("/usr/bin/gh", &["auth", "status", "-h", "github.com"], &[]) else {
        return (None, None);
    };
    let user = out
        .lines()
        .find_map(|l| l.split("account ").nth(1))
        .and_then(|r| r.split_whitespace().next())
        .map(str::to_owned);
    let storage = if out.contains("(keyring)") {
        Some("keyring".into())
    } else if out.contains("hosts.yml") || out.contains("oauth_token") {
        Some("plaintext".into())
    } else {
        None
    };
    (storage, user)
}

/// Archivos conocidos donde las herramientas guardan tokens en claro.
fn plaintext_secrets(home: &Path) -> Vec<PlaintextSecret> {
    let mut out = Vec::new();
    let read = |p: &PathBuf| fs::read_to_string(p).unwrap_or_default();
    let mut add = |p: PathBuf, what: &str, advice: &str| {
        out.push(PlaintextSecret {
            path: p.display().to_string(),
            what: what.into(),
            advice: advice.into(),
        });
    };
    let p = home.join(".git-credentials");
    if p.is_file() && !read(&p).trim().is_empty() {
        add(
            p,
            "Token de git en texto plano",
            "Usa «gh auth setup-git» o un helper con llavero y borra el archivo.",
        );
    }
    let p = home.join(".config/gh/hosts.yml");
    if read(&p).contains("oauth_token:") {
        add(
            p,
            "Token de GitHub CLI en texto plano",
            "Vuelve a iniciar sesión con «gh auth login» con el llavero desbloqueado.",
        );
    }
    let p = home.join(".docker/config.json");
    let docker = read(&p);
    if docker.contains("\"auth\"") && !docker.contains("credsStore") {
        add(
            p,
            "Credenciales de registros Docker sin cifrar",
            "Configura un credsStore (docker-credential-secretservice).",
        );
    }
    let p = home.join(".npmrc");
    if read(&p).contains("_authToken") {
        add(
            p,
            "Token de npm",
            "Usa una variable de entorno (NPM_TOKEN) en lugar de guardarlo en el archivo.",
        );
    }
    let p = home.join(".pypirc");
    if read(&p).contains("password") {
        add(
            p,
            "Contraseña/token de PyPI",
            "Usa keyring o una variable de entorno.",
        );
    }
    out
}

pub fn report() -> IdentityReport {
    let home = dirs::home_dir().unwrap_or_default();
    let agent = agent(&home);
    let keys = keys(&home, &agent.loaded_keys);
    let git = git_signing();
    let (gh_storage, gh_user) = gh_status();
    let plaintext = plaintext_secrets(&home);

    let mut warnings = Vec::new();
    if !agent.competing.is_empty() {
        warnings.push(format!(
            "Hay varios agentes SSH en marcha ({}): pueden quitarse SSH_AUTH_SOCK entre sí",
            agent.competing.join(", ")
        ));
    }
    if agent.socket.is_some() && !agent.reachable {
        warnings.push("El agente SSH configurado no responde".into());
    }
    for k in &keys {
        if k.has_passphrase == Some(false) {
            warnings.push(format!("La clave {} no tiene passphrase", k.file));
        }
        if !k.permissions_ok {
            warnings.push(format!(
                "La clave privada de {} tiene permisos abiertos (debe ser 600)",
                k.file
            ));
        }
    }
    if gh_storage.as_deref() == Some("plaintext") {
        warnings.push("El token de GitHub CLI está en texto plano".into());
    }
    if !plaintext.is_empty() && gh_storage.as_deref() != Some("plaintext") {
        warnings.push(format!(
            "{} archivo(s) con credenciales en texto plano",
            plaintext.len()
        ));
    }
    IdentityReport {
        agent,
        keys,
        git,
        gh_storage,
        gh_user,
        plaintext,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_kinds() {
        assert_eq!(agent_kind("/run/user/1000/ssh-agent.socket"), "openssh");
        assert_eq!(agent_kind("/run/user/1000/keyring/ssh"), "gnome-keyring");
        assert_eq!(agent_kind("/run/user/1000/gcr/ssh"), "gcr");
        assert_eq!(agent_kind("/run/user/1000/gnupg/S.gpg-agent.ssh"), "gpg");
    }

    #[test]
    fn fingerprints() {
        let raw = "256 SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdEfG user@pc (ED25519)\n";
        assert_eq!(
            parse_fingerprints(raw),
            ["SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdEfG"]
        );
        assert!(parse_fingerprints("The agent has no identities.\n").is_empty());
    }

    #[test]
    #[ignore = "lee el equipo real: cargo test -- --ignored --nocapture"]
    fn reads_this_machine() {
        let r = report();
        println!(
            "agente: {:?}\nclaves: {:?}\ngit: {:?}\ngh: {:?} {:?}\ntexto plano: {:?}\navisos: {:?}",
            r.agent, r.keys, r.git, r.gh_storage, r.gh_user, r.plaintext, r.warnings
        );
    }
}
