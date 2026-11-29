//! Validación de cada paso del plan contra el sistema real (¿existe el paquete?,
//! ¿el Flatpak está verificado en Flathub?, ¿ya está instalado?).

use super::*;

pub(super) fn valid_mise_tool(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 100
        && !t.starts_with('-')
        && !t.contains("..")
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_:/.@".contains(c))
}

pub(super) fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && !v.starts_with('-')
        && !v.contains("..")
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

/// Estado de un paquete apt: instalado, disponible o inexistente.
pub(super) fn apt_state(pkg: &str) -> &'static str {
    parse_apt_policy(&cmd_out("/usr/bin/apt-cache", &["policy", pkg]))
}

pub(super) fn parse_apt_policy(out: &str) -> &'static str {
    let field = |name: &str| {
        out.lines()
            .find_map(|l| l.trim().strip_prefix(name).map(|v| v.trim().to_owned()))
    };
    let real = |v: &Option<String>| v.as_deref().is_some_and(|v| !v.is_empty() && v != "(none)");
    match (field("Installed:"), field("Candidate:")) {
        (i, _) if real(&i) => "installed",
        (_, c) if real(&c) => "available",
        _ => "missing",
    }
}

pub(super) async fn flathub_verified(id: &str) -> Option<bool> {
    let r: Value = client()
        .ok()?
        .get(format!("https://flathub.org/api/v2/appstream/{id}"))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    if r.is_null() || r.get("id").is_none() && r.get("name").is_none() {
        return None;
    }
    Some(
        r.pointer("/metadata/flathub::verification::verified")
            .and_then(Value::as_str)
            == Some("true")
            || r.pointer("/metadata/flathub::verification::verified")
                .and_then(Value::as_bool)
                == Some(true),
    )
}

pub async fn validate(step: PlanStep) -> ValidatedStep {
    let vs = |status: &str, detail: String, executable: bool, step: PlanStep| ValidatedStep {
        step,
        status: status.into(),
        detail,
        executable,
    };
    match step.action.as_str() {
        "apt_install" => {
            if step.packages.is_empty()
                || step
                    .packages
                    .iter()
                    .any(|p| !crate::util::validate::package_name(p))
            {
                return vs(
                    "invalid",
                    "Nombres de paquete no válidos".into(),
                    false,
                    step,
                );
            }
            let states: Vec<(&String, &str)> =
                step.packages.iter().map(|p| (p, apt_state(p))).collect();
            if let Some((p, _)) = states.iter().find(|(_, s)| *s == "missing") {
                return vs(
                    "invalid",
                    format!("{p} no existe en tus repositorios"),
                    false,
                    step,
                );
            }
            if states.iter().all(|(_, s)| *s == "installed") {
                return vs("installed", "Ya está instalado".into(), false, step);
            }
            vs("ok", "Disponible en tus repositorios".into(), true, step)
        }
        "flatpak_install" => {
            if !crate::util::validate::flatpak_id(&step.app_id) {
                return vs("invalid", "Id de Flatpak no válido".into(), false, step);
            }
            if Command::new("/usr/bin/flatpak")
                .args(["info", &step.app_id])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                return vs("installed", "Ya está instalado".into(), false, step);
            }
            match flathub_verified(&step.app_id).await {
                Some(true) => vs(
                    "ok",
                    "En Flathub · verificado por su fabricante".into(),
                    true,
                    step,
                ),
                Some(false) => vs(
                    "ok",
                    "En Flathub · empaquetado por la comunidad (no verificado)".into(),
                    true,
                    step,
                ),
                None => vs("invalid", "No existe en Flathub".into(), false, step),
            }
        }
        "mise_use" => {
            if !valid_mise_tool(&step.tool) || !valid_version(&step.version) {
                return vs(
                    "invalid",
                    "Herramienta o versión no válidas".into(),
                    false,
                    step,
                );
            }
            if !Path::new("/usr/bin/mise").exists()
                && !dirs::home_dir()
                    .unwrap_or_default()
                    .join(".local/bin/mise")
                    .exists()
            {
                return vs("invalid", "mise no está instalado".into(), false, step);
            }
            vs(
                "ok",
                "Se instalará con mise y quedará en tu configuración global".into(),
                true,
                step,
            )
        }
        _ => vs(
            "manual",
            "Revísalo y ejecútalo tú (no se ejecuta automáticamente)".into(),
            false,
            step,
        ),
    }
}
