//! Mantenimiento del sistema: limpieza, diagnóstico y optimización.
//! Integra la funcionalidad de `clear_system.sh` de forma segura y visual.

pub mod cleanup;
pub mod diagnostics;
pub mod smart;

/// Acciones de mantenimiento puntuales (todas por el helper privilegiado).
pub const ACTIONS: &[&str] = &[
    "system-update",
    "dpkg-repair",
    "reset-failed",
    "fstrim",
    "drop-caches",
    "enable-firewall",
    "kernel-hardening",
    "lynis",
    "rkhunter",
];

#[cfg(test)]
mod live_tests {
    /// `cargo test -- --ignored --nocapture maintenance_on_this_machine`
    #[tokio::test]
    #[ignore]
    async fn maintenance_on_this_machine() {
        let home = dirs::home_dir().unwrap();
        let cleanup = super::cleanup::Cleanup::new(home, crate::infra::docker::DockerClient);
        let t = std::time::Instant::now();
        for i in cleanup.scan().await.unwrap() {
            println!(
                "{:<28} {:>10} {:?} {}",
                i.id,
                i.size_bytes
                    .map(|b| format!("{:.1} MB", b as f64 / 1e6))
                    .unwrap_or("?".into()),
                i.risk,
                i.note.unwrap_or_default()
            );
        }
        println!("scan: {:?}", t.elapsed());
        let systemd = crate::infra::systemd::SystemdClient::connect()
            .await
            .unwrap();
        for d in super::diagnostics::run(&systemd).await.unwrap() {
            println!(
                "{:?} {} — {} {:?}",
                d.status,
                d.title,
                d.summary,
                d.details.iter().take(2).collect::<Vec<_>>()
            );
        }
        for a in crate::app::startup::list().unwrap().iter().take(40) {
            println!(
                "startup: {:<40} enabled={} {} running={} other={}",
                a.name, a.enabled, a.origin, a.running, a.other_desktop
            );
        }
        println!(
            "connections: {}",
            crate::app::security::ports::connections().len()
        );
        println!(
            "profiles: {:?}",
            crate::app::profiles::load()
                .unwrap()
                .iter()
                .map(|p| &p.id)
                .collect::<Vec<_>>()
        );
    }
}
