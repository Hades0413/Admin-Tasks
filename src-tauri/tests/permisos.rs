//! La ventana solo puede invocar los comandos permitidos (denegar por defecto).
//! Cada comando registrado en `generate_handler!` debe estar también en
//! `build.rs` (genera su permiso) y en `capabilities/default.json` (lo concede);
//! si falta en alguno, la interfaz recibe «Command … not allowed by ACL».

use std::fs;
use std::path::Path;

fn read(rel: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).expect(rel)
}

fn registered_commands() -> Vec<String> {
    let lib = read("src/lib.rs");
    let start = lib.find("generate_handler![").expect("generate_handler");
    let block = &lib[start..start + lib[start..].find(']').expect("cierre")];
    block
        .split("commands::")
        .skip(1)
        .filter_map(|s| s.split(',').next())
        .filter_map(|path| path.rsplit("::").next())
        .map(|c| c.trim().to_owned())
        .collect()
}

#[test]
fn every_command_is_declared_and_allowed() {
    let build = read("build.rs");
    let caps = read("capabilities/default.json");
    let commands = registered_commands();
    assert!(
        commands.len() > 50,
        "no se encontraron los comandos de lib.rs"
    );
    let mut errors = Vec::new();
    for c in &commands {
        if !build.contains(&format!("\"{c}\"")) {
            errors.push(format!("{c}: falta en build.rs"));
        }
        let perm = format!("\"allow-{}\"", c.replace('_', "-"));
        if !caps.contains(&perm) {
            errors.push(format!("{c}: falta {perm} en capabilities/default.json"));
        }
    }
    assert!(
        errors.is_empty(),
        "comandos sin permiso:\n{}",
        errors.join("\n")
    );
}

/// Cada `call("comando")` de la interfaz debe existir en el backend y estar permitido.
#[test]
fn every_frontend_call_exists_and_is_allowed() {
    let api = read("../src/api/index.ts");
    let registered = registered_commands();
    let caps = read("capabilities/default.json");
    let calls: Vec<&str> = api
        .split("call<")
        .skip(1)
        .filter_map(|s| s.split_once("(\"").map(|(_, rest)| rest))
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert!(
        calls.len() > 50,
        "no se encontraron llamadas en src/api/index.ts"
    );
    let mut errors = Vec::new();
    for c in &calls {
        if !registered.iter().any(|r| r == c) {
            errors.push(format!(
                "{c}: la interfaz lo llama pero no está en generate_handler!"
            ));
        }
        if !caps.contains(&format!("\"allow-{}\"", c.replace('_', "-"))) {
            errors.push(format!("{c}: la interfaz lo llama pero no tiene permiso"));
        }
    }
    assert!(errors.is_empty(), "llamadas rotas:\n{}", errors.join("\n"));
}
