//! Paquetes: instalar, desinstalar por completo, restos, PHP y Snap.

use super::*;

/// Simula la purga y la rechaza si arrastra paquetes esenciales.
/// Instala un paquete de los repos configurados, sin recomendados. Se simula
/// antes y se cancela si la instalación fuera a eliminar algún paquete.
pub(super) fn apt_install(pkg: &str) -> (bool, String, String, Option<u64>) {
    let sim = process::run(
        "apt-get",
        &["-s", "install", "--no-install-recommends", pkg],
        2 * MIN,
    );
    if !sim.success {
        return (
            false,
            format!("{pkg} no se puede instalar (¿existe en tus repositorios?)"),
            sim.output,
            Some(0),
        );
    }
    if let Some(removed) = sim.output.lines().find_map(|l| l.strip_prefix("Remv ")) {
        let name = removed.split_whitespace().next().unwrap_or(removed);
        return (
            false,
            format!("Cancelado: instalar {pkg} eliminaría {name}"),
            sim.output,
            Some(0),
        );
    }
    let install = process::run(
        "apt-get",
        &["-y", "-q", "install", "--no-install-recommends", pkg],
        20 * MIN,
    );
    if install.success {
        (true, format!("{pkg} instalado"), install.output, None)
    } else {
        (
            false,
            format!("apt no pudo instalar {pkg}"),
            install.output,
            None,
        )
    }
}

pub(super) fn apt_purge(pkg: &str) -> (bool, String, String, Option<u64>) {
    if PROTECTED_PACKAGES.contains(&pkg) {
        return (
            false,
            format!("{pkg} es esencial para el sistema"),
            String::new(),
            Some(0),
        );
    }
    let sim = process::run("apt-get", &["-s", "purge", pkg], 2 * MIN);
    let removed: Vec<&str> = sim
        .output
        .lines()
        .filter_map(|l| l.strip_prefix("Purg ").or_else(|| l.strip_prefix("Remv ")))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    if !sim.success || removed.is_empty() {
        return (
            false,
            format!("No se puede desinstalar {pkg}"),
            sim.output,
            Some(0),
        );
    }
    if let Some(bad) = removed
        .iter()
        .find(|p| PROTECTED_PACKAGES.contains(&p.split(':').next().unwrap_or(p)))
    {
        return (
            false,
            format!("Cancelado: desinstalar {pkg} eliminaría también {bad}, que es esencial"),
            sim.output,
            Some(0),
        );
    }
    let purge = process::run("apt-get", &["-y", "-q", "purge", pkg], 20 * MIN);
    if !purge.success {
        return (
            false,
            format!("apt no pudo desinstalar {pkg}"),
            purge.output,
            None,
        );
    }
    let auto = process::run("apt-get", &["-y", "-q", "autoremove", "--purge"], 20 * MIN);
    (
        true,
        format!(
            "{pkg} desinstalado con su configuración ({} paquetes)",
            removed.len()
        ),
        format!("{}\n{}", purge.output, auto.output),
        None,
    )
}

pub(super) fn opt_remove(name: &str) -> (bool, String, String, Option<u64>) {
    let dir = Path::new("/opt").join(name);
    let Ok(meta) = fs::symlink_metadata(&dir) else {
        return (
            false,
            format!("/opt/{name} no existe"),
            String::new(),
            Some(0),
        );
    };
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || ["containerd", "java", "maven"].contains(&name)
    {
        return (
            false,
            format!("/opt/{name} no se puede borrar desde aquí"),
            String::new(),
            Some(0),
        );
    }
    // Si pertenece a un paquete, debe desinstalarse con apt (dpkg lo tiene registrado).
    let dir_str = dir.to_string_lossy().into_owned();
    let owned_by_dpkg = fs::read_dir("/var/lib/dpkg/info")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".list"))
        .any(|e| fs::read_to_string(e.path()).is_ok_and(|c| c.lines().any(|l| l == dir_str)));
    if owned_by_dpkg {
        return (
            false,
            format!("/opt/{name} pertenece a un paquete: desinstálalo como paquete apt"),
            String::new(),
            Some(0),
        );
    }
    let size = fs_clean::delete_older_than(&dir, None, &[], true).bytes;
    match fs::remove_dir_all(&dir) {
        Ok(()) => (
            true,
            format!("/opt/{name} eliminado"),
            String::new(),
            Some(size),
        ),
        Err(e) => (
            false,
            format!("No se pudo borrar /opt/{name}: {e}"),
            String::new(),
            Some(0),
        ),
    }
}

pub(super) fn apt_source_remove(file: &str) -> (bool, String, String, Option<u64>) {
    let path = Path::new("/etc/apt/sources.list.d").join(file);
    if file.starts_with("ubuntu") || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return (
            false,
            format!("Repositorio no válido: {file}"),
            String::new(),
            Some(0),
        );
    }
    match fs::remove_file(&path) {
        Ok(()) => (
            true,
            format!("Repositorio {file} eliminado"),
            String::new(),
            Some(0),
        ),
        Err(e) => (
            false,
            format!("No se pudo eliminar {file}: {e}"),
            String::new(),
            Some(0),
        ),
    }
}

/// Borra una clave de repositorio solo si ya ningún repositorio la usa.
pub(super) fn keyring_remove(file: &str) -> (bool, String, String, Option<u64>) {
    if file.starts_with("ubuntu") || file.starts_with("debian") {
        return (
            false,
            "Clave del sistema: no se toca".into(),
            String::new(),
            Some(0),
        );
    }
    let Some(path) = [
        "/usr/share/keyrings",
        "/etc/apt/keyrings",
        "/etc/apt/trusted.gpg.d",
    ]
    .iter()
    .map(|d| Path::new(d).join(file))
    .find(|p| p.is_file()) else {
        return (
            false,
            format!("Clave no encontrada: {file}"),
            String::new(),
            Some(0),
        );
    };
    let path_str = path.to_string_lossy().into_owned();
    let in_use = fs::read_dir("/etc/apt/sources.list.d")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .any(|e| fs::read_to_string(e.path()).is_ok_and(|c| c.contains(&path_str)));
    if in_use {
        return (
            true,
            format!("{file} lo sigue usando otro repositorio: se conserva"),
            String::new(),
            Some(0),
        );
    }
    match fs::remove_file(&path) {
        Ok(()) => (
            true,
            format!("Clave {file} eliminada"),
            String::new(),
            Some(0),
        ),
        Err(e) => (
            false,
            format!("No se pudo eliminar {file}: {e}"),
            String::new(),
            Some(0),
        ),
    }
}

/// Cambia php y sus comandos asociados (phar, phpize, php-config) a la versión indicada.
pub(super) fn php_use(v: &str) -> (bool, String, String, Option<u64>) {
    if !Path::new(&format!("/usr/bin/php{v}")).exists() {
        return (
            false,
            format!("PHP {v} no está instalado"),
            String::new(),
            Some(0),
        );
    }
    let mut output = String::new();
    let mut ok = true;
    let links = [
        ("php", format!("/usr/bin/php{v}")),
        ("phar", format!("/usr/bin/phar{v}")),
        ("phar.phar", format!("/usr/bin/phar.phar{v}")),
        ("phpize", format!("/usr/bin/phpize{v}")),
        ("php-config", format!("/usr/bin/php-config{v}")),
    ];
    for (name, target) in links {
        if !Path::new(&target).exists() {
            continue;
        }
        let out = process::run("update-alternatives", &["--set", name, &target], MIN);
        if name == "php" {
            ok = out.success;
        }
        output.push_str(&out.output);
        output.push('\n');
    }
    (
        ok,
        if ok {
            format!("PHP {v} es ahora la versión del sistema")
        } else {
            "update-alternatives falló".into()
        },
        output,
        Some(0),
    )
}

/// Paquetes instalados llamados `prefix` o `prefix-…` (p. ej. php8.1, php8.1-cli).
pub(super) fn installed_with_prefix(prefix: &str) -> Vec<String> {
    let status = fs::read_to_string("/var/lib/dpkg/status").unwrap_or_default();
    let dashed = format!("{prefix}-");
    status
        .split("\n\n")
        .filter(|b| b.lines().any(|l| l == "Status: install ok installed"))
        .filter_map(|b| b.lines().find_map(|l| l.strip_prefix("Package: ")))
        .filter(|n| *n == prefix || n.starts_with(&dashed))
        .filter(|n| {
            n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        })
        .map(str::to_owned)
        .collect()
}

pub(super) fn residual_packages() -> Vec<String> {
    let status = fs::read_to_string("/var/lib/dpkg/status").unwrap_or_default();
    status
        .split("\n\n")
        .filter(|b| b.lines().any(|l| l == "Status: deinstall ok config-files"))
        .filter_map(|b| {
            b.lines()
                .find_map(|l| l.strip_prefix("Package: "))
                .map(str::to_owned)
        })
        // Nombres de paquete Debian válidos (defensa en profundidad).
        .filter(|n| {
            n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        })
        .collect()
}

pub(super) fn snap_old_revisions() -> (bool, String, String, Option<u64>) {
    if !process::exists("snap") {
        return skipped("Snap no está instalado");
    }
    let list = process::run("snap", &["list", "--all"], 2 * MIN);
    let mut removed = 0;
    let mut output = String::new();
    for line in list
        .output
        .lines()
        .skip(1)
        .filter(|l| l.contains("disabled"))
    {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let (Some(name), Some(rev)) = (cols.first(), cols.get(2)) else {
            continue;
        };
        let valid = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && rev.chars().all(|c| c.is_ascii_digit());
        if !valid {
            continue;
        }
        let revision = format!("--revision={rev}");
        let out = process::run("snap", &["remove", name, &revision], 5 * MIN);
        if out.success {
            removed += 1;
        }
        output.push_str(&format!(
            "{name} rev {rev}: {}\n",
            if out.success { "eliminada" } else { "error" }
        ));
    }
    // La caché de snapd guarda copias duplicadas (hard links) de los .snap.
    fs_clean::delete_older_than(Path::new("/var/lib/snapd/cache"), None, &[], false);
    // El espacio liberado se mide por diferencia de espacio libre (None).
    (
        true,
        format!("{removed} revisiones antiguas de Snap eliminadas"),
        output,
        None,
    )
}
