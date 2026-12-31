//! Lectura de la salida de `apt-get` (ejecutado con `LC_ALL=C`). Funciones
//! puras: las usan la comprobación sin root y el ayudante.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Máximo de nombres por lista aprobada: la spec viaja como un solo argumento.
const MAX_APPROVED: usize = 500;
const MAX_TOKEN_LEN: usize = 128;

/// Lo que exigiría la actualización completa (`full-upgrade`). Tras confirmarlo
/// el usuario, es además lo único que el ayudante puede instalar o quitar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullUpgrade {
    /// Paquetes nuevos que se instalarían.
    pub install_new: Vec<String>,
    /// Paquetes que se quitarían.
    pub remove: Vec<String>,
}

/// `^[a-z0-9][a-z0-9+.-]+(:[a-z0-9-]+)?$`, con longitud limitada.
fn is_apt_token(token: &str) -> bool {
    let alnum = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let (name, arch) = match token.split_once(':') {
        Some((name, arch)) => (name, Some(arch)),
        None => (token, None),
    };
    token.len() <= MAX_TOKEN_LEN
        && name.len() >= 2
        && name.starts_with(alnum)
        && name.chars().all(|c| alnum(c) || "+.-".contains(c))
        && arch.is_none_or(|a| !a.is_empty() && a.chars().all(|c| alnum(c) || c == '-'))
}

impl FullUpgrade {
    /// Listas acotadas y solo con nombres de paquete válidos.
    pub fn is_valid(&self) -> bool {
        [&self.install_new, &self.remove]
            .iter()
            .all(|list| list.len() <= MAX_APPROVED && list.iter().all(|t| is_apt_token(t)))
    }

    /// `instalar;quitar`, con los nombres separados por `/` (ninguno de los dos
    /// signos cabe en un nombre, y tampoco la coma que separa tareas).
    pub fn to_spec(&self) -> String {
        format!("{};{}", self.install_new.join("/"), self.remove.join("/"))
    }

    pub fn from_spec(spec: &str) -> Option<Self> {
        let (install, remove) = spec.split_once(';')?;
        let list = |s: &str| {
            s.split('/')
                .filter(|_| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let approved = Self {
            install_new: list(install),
            remove: list(remove),
        };
        approved.is_valid().then_some(approved)
    }

    /// Lo que una simulación instalaría de nuevo o quitaría sin estar aprobado.
    /// Vacío: la simulación cabe en lo aprobado.
    pub fn unapproved(&self, simulation: &str) -> Self {
        let beyond = |found: &mut dyn Iterator<Item = &str>, approved: &[String]| {
            let approved: HashSet<&str> = approved.iter().map(String::as_str).collect();
            found
                .filter(|t| !approved.contains(t))
                .map(str::to_owned)
                .collect()
        };
        Self {
            install_new: beyond(&mut new_installs(simulation), &self.install_new),
            remove: beyond(&mut removals(simulation), &self.remove),
        }
    }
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

/// Líneas `Remv pkg [versión]` de `apt-get -s` (`Purg` si apt purga).
pub fn removals(raw: &str) -> impl Iterator<Item = &str> {
    raw.lines().filter_map(|line| {
        let rest = line
            .strip_prefix("Remv ")
            .or_else(|| line.strip_prefix("Purg "))?;
        rest.split_whitespace().next()
    })
}

/// Líneas `Inst` sin versión anterior: paquetes que no estaban instalados.
/// Solo mira lo imprescindible, para que ninguna línea rara se cuele.
fn new_installs(raw: &str) -> impl Iterator<Item = &str> {
    raw.lines().filter_map(|line| {
        let (token, rest) = line.strip_prefix("Inst ")?.split_once(' ')?;
        (!rest.starts_with('[')).then_some(token)
    })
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
    fn simulation_must_fit_what_was_approved() {
        let approved = FullUpgrade {
            install_new: vec!["nvidia-firmware-595-595.112.13".into()],
            remove: vec!["linux-modules-nvidia-595-open-7.0.0-44-generic".into()],
        };
        assert_eq!(approved.unapproved(FULL), FullUpgrade::default());
        // Aprobar de más no molesta; que aparezca algo nuevo, sí.
        let changed = format!(
            "{FULL}Remv gdm3 [46]\nPurg libfoo:i386 [1]\nInst sorpresa (1.0 Ubuntu:24.04/noble [all])\n"
        );
        let extra = approved.unapproved(&changed);
        assert_eq!(extra.remove, ["gdm3", "libfoo:i386"]);
        assert_eq!(extra.install_new, ["sorpresa"]);
        let nothing = FullUpgrade::default().unapproved(FULL);
        assert_eq!(nothing.install_new.len(), 1);
        assert_eq!(nothing.remove.len(), 1);
    }

    #[test]
    fn approved_spec_is_strictly_validated() {
        for ok in [";", "libc6:i386/g++;", ";a0/linux-image-7.0.0-1"] {
            let parsed = FullUpgrade::from_spec(ok).map(|a| a.to_spec());
            assert_eq!(parsed.as_deref(), Some(ok), "{ok}");
        }
        let long = "a".repeat(MAX_TOKEN_LEN + 1);
        let many = vec!["ab"; MAX_APPROVED + 1].join("/");
        for bad in [
            "",
            "ab",
            "a;",
            "-ab;",
            ";--purge",
            "Ab;",
            "ab//cd;",
            "ab/;",
            "ab;cd;ef",
            "ab:;",
            "ab:i386:x;",
            "../etc;",
            "ab cd;",
            "ab,apt-clean;",
            "$(id);",
            &format!("{long};"),
            &format!(";{many}"),
        ] {
            assert_eq!(FullUpgrade::from_spec(bad), None, "{bad}");
        }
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
