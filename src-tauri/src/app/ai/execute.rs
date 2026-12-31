//! Ejecución de los pasos aprobados: se vuelven a validar y solo se usan las
//! acciones de la lista cerrada (apt mediante el helper, Flatpak y mise).

use super::*;

/// Anota lo instalado en las listas de dotfiles (si existen) para que sea reproducible.
pub(super) fn record(settings: &AiSettings, file: &str, entries: &[String]) {
    let path = crate::util::expand_home(&settings.dotfiles_dir)
        .join("packages")
        .join(file);
    let Ok(current) = std::fs::read_to_string(&path) else {
        return;
    };
    let new: Vec<&String> = entries
        .iter()
        .filter(|e| {
            !current
                .lines()
                .any(|l| l.split('#').next().unwrap_or("").trim() == e.as_str())
        })
        .collect();
    if new.is_empty() {
        return;
    }
    let mut text = current;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    for e in new {
        text.push_str(&format!(
            "{e}    # añadido por el asistente de Admin Tasks\n"
        ));
    }
    let _ = std::fs::write(&path, text);
}

pub(super) fn report(task: &str, ok: bool, message: String, output: String) -> TaskReport {
    TaskReport {
        task: task.to_owned(),
        ok,
        message,
        freed_bytes: 0,
        kept_back: 0,
        output,
    }
}

/// Ejecuta los pasos aprobados. Se vuelven a validar aquí: nunca se confía en la interfaz.
pub async fn execute<F>(
    settings: &AiSettings,
    steps: Vec<PlanStep>,
    mut on_report: F,
) -> AppResult<Vec<TaskReport>>
where
    F: FnMut(&TaskReport) + Send,
{
    let mut reports = Vec::new();
    for step in steps {
        let checked = validate(step).await;
        if !checked.executable {
            let r = report(
                "ai:skip",
                false,
                format!("{}: {}", checked.step.title, checked.detail),
                String::new(),
            );
            on_report(&r);
            reports.push(r);
            continue;
        }
        let s = checked.step;
        let result = match s.action.as_str() {
            "apt_install" => {
                let ids: Vec<String> = s
                    .packages
                    .iter()
                    .map(|p| format!("apt-install:{p}"))
                    .collect();
                let rs = crate::infra::privileged::run_root_tasks(&ids, |r| on_report(r)).await?;
                if rs.iter().all(|r| r.ok) {
                    record(settings, "apt-apps.txt", &s.packages);
                }
                reports.extend(rs);
                continue;
            }
            "flatpak_install" => {
                let out = run_program(
                    Path::new("/usr/bin/flatpak"),
                    &["install", "-y", "--noninteractive", "flathub", &s.app_id],
                    Duration::from_secs(30 * 60),
                )
                .await?;
                if out.success {
                    record(settings, "flatpak.txt", std::slice::from_ref(&s.app_id));
                }
                crate::app::action_log::record(
                    &format!("{} instalado (asistente IA)", s.app_id),
                    &format!("flatpak-install:{}", s.app_id),
                    out.success,
                    Some(format!("flatpak-uninstall:{}", s.app_id)),
                );
                report(
                    "ai:flatpak",
                    out.success,
                    if out.success {
                        format!("{} instalado", s.app_id)
                    } else {
                        format!("No se pudo instalar {}", s.app_id)
                    },
                    out.output,
                )
            }
            _ => {
                let spec = format!("{}@{}", s.tool, s.version);
                let mise = if Path::new("/usr/bin/mise").exists() {
                    PathBuf::from("/usr/bin/mise")
                } else {
                    crate::util::expand_home("~/.local/bin/mise")
                };
                let out = run_program(
                    &mise,
                    &["use", "--global", "--yes", &spec],
                    Duration::from_secs(30 * 60),
                )
                .await?;
                report(
                    "ai:mise",
                    out.success,
                    if out.success {
                        format!("{spec} instalado y fijado")
                    } else {
                        format!("mise no pudo instalar {spec}")
                    },
                    out.output,
                )
            }
        };
        on_report(&result);
        reports.push(result);
    }
    Ok(reports)
}
