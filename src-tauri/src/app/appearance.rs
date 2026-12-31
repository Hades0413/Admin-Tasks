//! Apariencia del escritorio: modo claro/oscuro de GNOME y colores del tema GTK
//! activo (los `@define-color` de su gtk.css), para que Admin Tasks pueda
//! integrarse con el tema del usuario como el resto de apps.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopAppearance {
    /// "prefer-dark", "prefer-light" o "default"
    pub color_scheme: String,
    pub gtk_theme: String,
    /// Colores del tema GTK (nombre → #rrggbb o rgba(...)).
    pub colors: BTreeMap<String, String>,
    /// Los cambios se avisan con un evento: la interfaz no necesita sondear.
    pub watched: bool,
}

/// ¿Un `SettingChanged` del portal cambia algo de [`DesktopAppearance`]?
pub fn affects_appearance(namespace: &str, key: &str) -> bool {
    matches!(
        namespace,
        "org.freedesktop.appearance" | "org.gnome.desktop.interface"
    ) && matches!(key, "gtk-theme" | "color-scheme" | "accent-color")
}

/// Colores que interesan para la interfaz.
const WANTED: &[&str] = &[
    "theme_bg_color",
    "theme_fg_color",
    "theme_base_color",
    "theme_text_color",
    "theme_selected_bg_color",
    "theme_selected_fg_color",
    "theme_unfocused_fg_color",
    "theme_unfocused_base_color",
    "borders",
    "warning_color",
    "error_color",
    "success_color",
];

fn gsetting(key: &str) -> String {
    Command::new("/usr/bin/gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .stdin(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_matches('\'')
                .to_owned()
        })
        .unwrap_or_default()
}

fn valid_theme_name(t: &str) -> bool {
    !t.is_empty() && t.len() <= 100 && !t.contains('/') && !t.starts_with('.')
}

fn theme_css(theme: &str, dark: bool) -> Option<String> {
    let home = dirs::home_dir().unwrap_or_default();
    let dirs = [
        home.join(".local/share/themes"),
        home.join(".themes"),
        PathBuf::from("/usr/share/themes"),
    ];
    let files: &[&str] = if dark {
        &["gtk-dark.css", "gtk.css"]
    } else {
        &["gtk.css"]
    };
    dirs.iter()
        .flat_map(|d| {
            files
                .iter()
                .map(move |f| d.join(theme).join("gtk-3.0").join(f))
        })
        .find_map(|p| fs::read_to_string(p).ok())
}

/// Solo valores literales seguros (hex, rgb/rgba) o referencias a otro color.
fn literal(value: &str) -> bool {
    let v = value.trim();
    (v.starts_with('#')
        && (4..=9).contains(&v.len())
        && v[1..].chars().all(|c| c.is_ascii_hexdigit()))
        || ((v.starts_with("rgb(") || v.starts_with("rgba("))
            && v.ends_with(')')
            && v.chars()
                .all(|c| c.is_ascii_digit() || "rgba(),. %".contains(c)))
}

pub fn parse_colors(css: &str) -> BTreeMap<String, String> {
    let mut defs: BTreeMap<String, String> = BTreeMap::new();
    for line in css.lines() {
        let Some(rest) = line.trim().strip_prefix("@define-color ") else {
            continue;
        };
        let Some((name, value)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        defs.entry(name.to_owned())
            .or_insert_with(|| value.trim().trim_end_matches(';').trim().to_owned());
    }
    let resolve = |v: &str| -> Option<String> {
        let mut cur = v.to_owned();
        for _ in 0..4 {
            match cur.strip_prefix('@') {
                Some(r) => cur = defs.get(r)?.clone(),
                None => break,
            }
        }
        literal(&cur).then_some(cur)
    };
    WANTED
        .iter()
        .filter_map(|n| {
            defs.get(*n)
                .and_then(|v| resolve(v))
                .map(|v| ((*n).to_owned(), v))
        })
        .collect()
}

pub fn current(watched: bool) -> DesktopAppearance {
    let color_scheme = gsetting("color-scheme");
    let gtk_theme = gsetting("gtk-theme");
    let colors = if valid_theme_name(&gtk_theme) {
        theme_css(&gtk_theme, color_scheme == "prefer-dark")
            .map(|c| parse_colors(&c))
            .unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    DesktopAppearance {
        color_scheme,
        gtk_theme,
        colors,
        watched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_portal_changes() {
        assert!(affects_appearance(
            "org.freedesktop.appearance",
            "color-scheme"
        ));
        assert!(affects_appearance(
            "org.gnome.desktop.interface",
            "gtk-theme"
        ));
        assert!(!affects_appearance(
            "org.gnome.desktop.interface",
            "clock-format"
        ));
        assert!(!affects_appearance("org.gnome.desktop.sound", "gtk-theme"));
    }

    #[test]
    fn parses_theme_colors() {
        let css = "@define-color theme_bg_color #161925;\n@define-color accent #f09f26;\n@define-color theme_selected_bg_color @accent;\n@define-color theme_fg_color rgba(195,199,209,1);\n@define-color borders shade(@theme_bg_color, 0.5);\n@define-color evil url(javascript:alert(1));\n";
        let c = parse_colors(css);
        assert_eq!(c.get("theme_bg_color").map(String::as_str), Some("#161925"));
        assert_eq!(
            c.get("theme_selected_bg_color").map(String::as_str),
            Some("#f09f26")
        );
        assert_eq!(
            c.get("theme_fg_color").map(String::as_str),
            Some("rgba(195,199,209,1)")
        );
        // Funciones de GTK y valores raros se descartan
        assert!(!c.contains_key("borders"));
    }

    #[test]
    #[ignore = "lee el tema real: cargo test -- --ignored --nocapture"]
    fn reads_this_desktop() {
        println!("{:?}", current(false));
    }
}
