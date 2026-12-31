//! Portal de ajustes del escritorio (`org.freedesktop.portal.Settings`).

use std::time::Duration;

use futures_util::{Stream, StreamExt};
use zbus::{Connection, OwnedVariant, Proxy};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
/// Espera máxima a que responda el portal (puede tener que arrancar).
const TIMEOUT: Duration = Duration::from_secs(10);

/// Cambios de ajustes como `(namespace, clave)`. Falla si no hay portal o no
/// publica los ajustes de GNOME (sin ellos no se avisaría del tema GTK).
pub async fn setting_changes(
    session: &Connection,
) -> zbus::Result<impl Stream<Item = (String, String)> + Unpin + use<>> {
    let subscribe = async {
        let proxy = Proxy::new(session, DESTINATION, PATH, INTERFACE).await?;
        // Primero la suscripción: así no se pierde un cambio entre medias.
        let signals = proxy.receive_signal("SettingChanged").await?;
        let _: OwnedVariant = proxy
            .call("Read", &("org.gnome.desktop.interface", "gtk-theme"))
            .await?;
        Ok::<_, zbus::Error>(signals)
    };
    let signals = tokio::time::timeout(TIMEOUT, subscribe)
        .await
        .map_err(|_| zbus::Error::Failure("el portal no responde".into()))??;
    Ok(Box::pin(signals.filter_map(|message| async move {
        let (namespace, key, _) = message
            .body()
            .deserialize::<(String, String, OwnedVariant)>()
            .ok()?;
        Some((namespace, key))
    })))
}
