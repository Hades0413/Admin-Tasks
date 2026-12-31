//! Utilidades compartidas sin dependencias de la app (tiempo, rutas, formatos
//! y validación de identificadores que llegan de la interfaz o de la IA).

use std::path::PathBuf;

/// Milisegundos desde la época Unix.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// Expande `~` y `~/…` a la carpeta personal (el resto se deja igual).
pub fn expand_home(p: &str) -> PathBuf {
    let p = p.trim();
    let home = dirs::home_dir().unwrap_or_default();
    match p {
        "~" => home,
        _ => match p.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(p),
        },
    }
}

/// [`expand_home`] como texto (para argumentos de programas externos).
pub fn expand_home_string(p: &str) -> String {
    expand_home(p).to_string_lossy().into_owned()
}

/// Tamaño legible en unidades decimales («1.2 GB», «350 MB»).
pub fn human_bytes(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", b as f64 / 1e6)
    }
}

/// Último resultado de una operación cara (auditoría, actualizaciones…) con su
/// antigüedad: así abrir la app no repite el trabajo hecho hace un momento.
pub struct Cached<T> {
    slot: std::sync::Mutex<Option<(std::time::Instant, T)>>,
}

impl<T: Clone> Cached<T> {
    pub const fn new() -> Self {
        Self {
            slot: std::sync::Mutex::new(None),
        }
    }

    /// El valor guardado si tiene menos de `max_age`.
    pub fn get(&self, max_age: std::time::Duration) -> Option<T> {
        let slot = self.slot.lock().ok()?;
        slot.as_ref()
            .filter(|(t, _)| t.elapsed() < max_age)
            .map(|(_, v)| v.clone())
    }

    pub fn set(&self, value: T) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = Some((std::time::Instant::now(), value));
        }
    }

    pub fn clear(&self) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = None;
        }
    }
}

/// Espera a que un flujo lleve `quiet` sin emitir (agrupa ráfagas de señales).
pub async fn settle<S>(stream: &mut S, quiet: std::time::Duration)
where
    S: futures_util::Stream + Unpin,
{
    use futures_util::StreamExt;
    while let Ok(Some(_)) = tokio::time::timeout(quiet, stream.next()).await {}
}

/// Validación de identificadores externos (defensa en profundidad: el helper
/// privilegiado vuelve a validar con sus propias reglas).
pub mod validate {
    /// Nombre de paquete de Debian/Ubuntu.
    pub fn package_name(p: &str) -> bool {
        (2..=100).contains(&p.len())
            && p.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c))
    }

    /// Id de aplicación Flatpak (`org.ejemplo.App`).
    pub fn flatpak_id(id: &str) -> bool {
        id.len() <= 255
            && !id.starts_with('-')
            && id.split('.').count() >= 3
            && id.split('.').all(|seg| {
                !seg.is_empty()
                    && seg
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_home_and_formats() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/Documentos"), home.join("Documentos"));
        assert_eq!(expand_home("/media/x"), PathBuf::from("/media/x"));
        assert_eq!(human_bytes(1_500_000_000), "1.5 GB");
        assert_eq!(human_bytes(350_000_000), "350 MB");
    }

    #[test]
    fn cache_respects_age() {
        let c: Cached<u32> = Cached::new();
        assert_eq!(c.get(std::time::Duration::from_secs(60)), None);
        c.set(7);
        assert_eq!(c.get(std::time::Duration::from_secs(60)), Some(7));
        assert_eq!(c.get(std::time::Duration::ZERO), None);
        c.clear();
        assert_eq!(c.get(std::time::Duration::from_secs(60)), None);
    }

    #[tokio::test]
    async fn settle_consumes_a_burst() {
        use futures_util::StreamExt;
        let quiet = std::time::Duration::from_millis(20);
        let mut burst = futures_util::stream::iter([1, 2, 3]);
        settle(&mut burst, quiet).await;
        assert_eq!(burst.next().await, None);
        let mut idle = futures_util::stream::pending::<u8>();
        settle(&mut idle, quiet).await;
    }

    #[test]
    fn validates_ids() {
        assert!(validate::package_name("postgresql-client-16"));
        assert!(!validate::package_name("rm -rf"));
        assert!(!validate::package_name("-o"));
        assert!(validate::flatpak_id("com.github.tchx84.Flatseal"));
        assert!(!validate::flatpak_id("flatseal"));
        assert!(!validate::flatpak_id("com.x.y;rm"));
        assert!(!validate::flatpak_id("--system.a.b"));
    }
}
