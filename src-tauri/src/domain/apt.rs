//! Lectura de la salida de `apt-get` (ejecutado con `LC_ALL=C`). Funciones
//! puras: las usan la comprobación sin root y el ayudante.

use std::collections::HashSet;

use serde::Serialize;

/// Lo que exigiría la actualización completa (`full-upgrade`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullUpgrade {
    /// Paquetes nuevos que se instalarían.
    pub install_new: Vec<String>,
    /// Paquetes que se quitarían.
    pub remove: Vec<String>,
}

/// Paquete tal como lo nombra apt; `token` lleva `:arch` si no es la nativa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimPackage<'a> {
    pub token: &'a str,
    pub arch: &'a str,
}

impl SimPackage<'_> {
    pub fn name(&self) -> &str {
        package_name(self.token)
    }
}

/// Nombre sin el sufijo de arquitectura.
pub fn package_name(token: &str) -> &str {
    token.split_once(':').map_or(token, |(name, _)| name)
}

/// Líneas `Inst` de `apt-get -s`:
/// `Inst pkg [vieja] (nueva Origen:x/suite [arch])`.
pub fn installs(raw: &str) -> impl Iterator<Item = SimPackage<'_>> {
    raw.lines().filter_map(|line| {
        let (token, rest) = line.strip_prefix("Inst ")?.split_once(' ')?;
        let candidate = rest.split_once('(')?.1.split_once(')')?.0;
        let arch = candidate.rsplit_once('[')?.1.split_once(']')?.0;
        Some(SimPackage { token, arch })
    })
}

/// Líneas `Remv pkg [versión]` de `apt-get -s`.
pub fn removals(raw: &str) -> impl Iterator<Item = &str> {
    raw.lines()
        .filter_map(|line| line.strip_prefix("Remv ")?.split_whitespace().next())
}

/// Paquetes que `upgrade` deja sin aplicar y `full-upgrade` sí aplicaría, más
/// lo que este instalaría y quitaría. `upgradable` son pares (nombre, arch).
///
/// Los aplazados por Ubuntu («phasing») o fijados con `apt-mark hold` no salen
/// en ninguna de las dos simulaciones: no cuentan, la completa no los toca.
pub fn held_back(
    upgradable: &[(&str, &str)],
    upgrade: &str,
    full_upgrade: &str,
) -> (Vec<String>, FullUpgrade) {
    let known: HashSet<(&str, &str)> = upgradable.iter().copied().collect();
    let applied: HashSet<(&str, &str)> = installs(upgrade)
        .map(|p| (package_name(p.token), p.arch))
        .collect();
    let mut held = Vec::new();
    let mut plan = FullUpgrade {
        install_new: Vec::new(),
        remove: removals(full_upgrade).map(str::to_owned).collect(),
    };
    for p in installs(full_upgrade) {
        let key = (p.name(), p.arch);
        if !known.contains(&key) {
            plan.install_new.push(p.token.to_owned());
        } else if !applied.contains(&key) {
            held.push(p.token.to_owned());
        }
    }
    (held, plan)
}

/// `N` de la línea final `… N to remove and N not upgraded.`
fn not_upgraded(raw: &str) -> Option<u32> {
    raw.lines().rev().find_map(|line| {
        let head = line.trim().strip_suffix(" not upgraded.")?;
        head.rsplit(' ').next()?.parse().ok()
    })
}

/// Paquetes que apt lista como aplazados por «phasing» (líneas sangradas).
fn phased(raw: &str) -> usize {
    raw.lines()
        .skip_while(|l| !l.starts_with("The following upgrades have been deferred due to phasing"))
        .skip(1)
        .take_while(|l| l.starts_with(' '))
        .map(|l| l.split_whitespace().count())
        .sum()
}

/// Paquetes retenidos tras un `apt-get upgrade`, sin contar los que Ubuntu
/// aplaza a propósito (llegan solos más adelante).
pub fn kept_back(raw: &str) -> u32 {
    let deferred = u32::try_from(phased(raw)).unwrap_or(u32::MAX);
    not_upgraded(raw).unwrap_or(0).saturating_sub(deferred)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPGRADE: &str = "\
NOTE: This is only a simulation!
Reading package lists...
Calculating upgrade...
The following packages have been kept back:
  nvidia-driver-595-open libfoo:i386
The following packages will be upgraded:
  openssl
1 upgraded, 0 newly installed, 0 to remove and 2 not upgraded.
Inst openssl [3.0.13-0ubuntu3.5] (3.0.13-0ubuntu3.6 Ubuntu:24.04/noble-updates, Ubuntu:24.04/noble-security [amd64])
Conf openssl (3.0.13-0ubuntu3.6 Ubuntu:24.04/noble-updates [amd64])
";

    const FULL: &str = "\
Calculating upgrade...
3 upgraded, 1 newly installed, 1 to remove and 0 not upgraded.
Remv linux-modules-nvidia-595-open-7.0.0-44-generic [7.0.0-44.44~24.04.1+1]
Inst openssl [3.0.13-0ubuntu3.5] (3.0.13-0ubuntu3.6 Ubuntu:24.04/noble-updates [amd64])
Inst nvidia-firmware-595-595.112.13 (595.112.13-0ubuntu0.24.04.1 Ubuntu:24.04/noble-updates [amd64])
Inst nvidia-driver-595-open [595.112.07-0ubuntu0.24.04.1] (595.112.13-0ubuntu0.24.04.1 Ubuntu:24.04/noble-updates [amd64])
Inst libfoo:i386 [1.0] (1.1 Ubuntu:24.04/noble-updates [i386]) []
Conf nvidia-driver-595-open (595.112.13-0ubuntu0.24.04.1 Ubuntu:24.04/noble-updates [amd64])
";

    #[test]
    fn held_packages_and_full_upgrade_plan() {
        let upgradable = [
            ("openssl", "amd64"),
            ("nvidia-driver-595-open", "amd64"),
            ("libfoo", "i386"),
            ("fijado", "amd64"),
        ];
        let (held, plan) = held_back(&upgradable, UPGRADE, FULL);
        assert_eq!(held, ["nvidia-driver-595-open", "libfoo:i386"]);
        assert_eq!(plan.install_new, ["nvidia-firmware-595-595.112.13"]);
        assert_eq!(
            plan.remove,
            ["linux-modules-nvidia-595-open-7.0.0-44-generic"]
        );
    }

    #[test]
    fn summary_counts() {
        assert_eq!(kept_back(UPGRADE), 2);
        assert_eq!(kept_back(FULL), 0);
        assert_eq!(kept_back("E: Could not get lock"), 0);
        let phasing = "\
The following upgrades have been deferred due to phasing:
  a b
  c
The following packages have been kept back:
  d
0 upgraded, 0 newly installed, 0 to remove and 4 not upgraded.
1 not fully installed or removed.
";
        assert_eq!(kept_back(phasing), 1);
    }
}
