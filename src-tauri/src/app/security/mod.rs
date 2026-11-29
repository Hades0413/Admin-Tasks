//! Auditoría de seguridad.
//!
//! Diseño:
//! 1. Se recogen los "hechos" una sola vez y de forma asíncrona ([`ScanContext`]):
//!    unidades de systemd, contenedores, sockets en escucha, grupos...
//! 2. Cada comprobación implementa [`SecurityCheck`] y evalúa ese contexto.
//!    Añadir una nueva solo requiere implementar el trait y registrarla en
//!    [`Scanner::with_default_checks`] (principio abierto/cerrado).
//! 3. Las comprobaciones se ejecutan en paralelo en el pool bloqueante y un
//!    pánico en una de ellas se convierte en un resultado `Error`, sin tumbar
//!    el resto del análisis.
//!
//! Todas las comprobaciones son de solo lectura y nunca exponen secretos:
//! como mucho indican archivo y línea.

pub mod checks;
mod context;
pub mod fixes;
pub mod levels;
pub mod ports;
pub mod trivy;

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub use context::ScanContext;

use crate::app::settings::Settings;
use crate::domain::security::{CheckStatus, Finding, SecurityReport};
use crate::error::AppResult;
use crate::infra::docker::DockerClient;
use crate::infra::systemd::SystemdClient;

pub trait SecurityCheck: Send + Sync {
    fn id(&self) -> &'static str;
    fn category(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn run(&self, ctx: &ScanContext) -> Vec<Finding>;

    /// Hallazgo base con id, categoría y título de esta comprobación.
    fn finding(&self) -> Finding {
        Finding::new(self.id(), self.category(), self.title())
    }
}

pub struct Scanner {
    checks: Vec<Arc<dyn SecurityCheck>>,
}

impl Scanner {
    pub fn with_default_checks() -> Self {
        Self {
            checks: checks::all(),
        }
    }

    pub async fn run(
        &self,
        systemd: &SystemdClient,
        docker: &DockerClient,
        settings: Settings,
    ) -> AppResult<SecurityReport> {
        let started = Instant::now();
        let ctx = Arc::new(ScanContext::gather(systemd, docker, settings).await?);

        let handles: Vec<_> =
            self.checks
                .iter()
                .cloned()
                .map(|check| {
                    let ctx = Arc::clone(&ctx);
                    tokio::task::spawn_blocking(move || {
                        std::panic::catch_unwind(AssertUnwindSafe(|| check.run(&ctx)))
                            .unwrap_or_else(|_| {
                                vec![
                                    check
                                        .finding()
                                        .error("la comprobación falló de forma inesperada"),
                                ]
                            })
                    })
                })
                .collect();

        let mut findings = Vec::new();
        for handle in handles {
            findings.extend(handle.await?);
        }
        findings.sort_by(|a, b| {
            let rank = |f: &Finding| match f.status {
                CheckStatus::Fail => 0,
                CheckStatus::Error => 1,
                CheckStatus::Pass => 2,
            };
            (rank(a), a.severity, a.category, &a.title).cmp(&(
                rank(b),
                b.severity,
                b.category,
                &b.title,
            ))
        });

        Ok(SecurityReport {
            generated_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or_default(),
            duration_ms: started.elapsed().as_millis() as u64,
            score: score(&findings),
            findings,
        })
    }
}

/// Curva decreciente `100 / (1 + penalización/50)`: un crítico deja 67, uno
/// alto 83, y nunca llega a 0, así se sigue apreciando la mejora al corregir.
fn score(findings: &[Finding]) -> u8 {
    let penalty: u32 = findings
        .iter()
        .filter(|f| f.status == CheckStatus::Fail)
        .map(|f| f.severity.weight())
        .sum();
    (100.0 / (1.0 + f64::from(penalty) / 50.0)).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::security::Severity;

    #[test]
    fn score_penalizes_by_severity() {
        let f = |s| Finding::new("x", "x", "x").fail(s, "");
        assert_eq!(score(&[]), 100);
        assert_eq!(score(&[f(Severity::Critical)]), 67);
        assert_eq!(score(&[f(Severity::High)]), 83);
        assert_eq!(score(&[Finding::new("x", "x", "x").pass("ok")]), 100);
        let many = score(&vec![f(Severity::Critical); 10]);
        assert!(many > 0 && many < 20);
    }
}
