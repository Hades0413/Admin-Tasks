// Prueba de humo de extremo a extremo: abre la app COMPILADA con tauri-driver,
// recorre todas las pestañas del menú y falla si alguna muestra un error
// (banner de error, aviso rojo o «not allowed by ACL»).
//
// Requisitos (una vez):
//   sudo apt install webkit2gtk-driver
//   cargo install tauri-driver --locked
// Uso:
//   pnpm tauri build --no-bundle   (o un build release previo)
//   pnpm test:e2e
//
// Sin dependencias: habla el protocolo WebDriver con fetch.

import { spawn } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";

const APP = process.env.APP ?? new URL("../src-tauri/target/release/admin-tasks", import.meta.url).pathname;
const DRIVER = process.env.TAURI_DRIVER ?? `${process.env.HOME}/.cargo/bin/tauri-driver`;
const BASE = "http://127.0.0.1:4444";
const TAB_WAIT_MS = Number(process.env.TAB_WAIT_MS ?? 3000);

async function wd(method, path, body) {
  const res = await fetch(`${BASE}${path}`, {
    method,
    headers: { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const json = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(`${method} ${path}: ${JSON.stringify(json.value ?? json)}`);
  return json.value;
}

async function waitForDriver() {
  for (let i = 0; i < 50; i++) {
    try {
      await wd("GET", "/status");
      return;
    } catch {
      await sleep(200);
    }
  }
  throw new Error("tauri-driver no respondió en 10 s");
}

const driver = spawn(DRIVER, [], {
  stdio: ["ignore", "inherit", "inherit"],
  // La app permite una segunda instancia aunque ya esté abierta
  env: { ...process.env, ADMIN_TASKS_E2E: "1" },
});

let session;
const failures = [];
try {
  await waitForDriver();
  const created = await wd("POST", "/session", {
    capabilities: { alwaysMatch: { "tauri:options": { application: APP } } },
  });
  session = created.sessionId;
  const run = (script) => wd("POST", `/session/${session}/execute/sync`, { script, args: [] });
  // Espera a que la app cargue de verdad (con la pantalla bloqueada WebKit va más lento)
  const ready = async () => {
    for (let i = 0; i < 100; i++) {
      const ok = await run(`return document.readyState === "complete" && !!document.querySelector("nav.nav .nav-item")`).catch(() => false);
      if (ok) return;
      await sleep(200);
    }
    throw new Error("la app no cargó en 20 s");
  };

  await ready();
  // Saltar el asistente de primer uso y ver todas las pestañas
  await run(`localStorage.setItem("admin-tasks.onboarded","1"); localStorage.setItem("admin-tasks.ui-mode","advanced"); location.reload();`);
  await sleep(500);
  await ready();

  const labels = await run(`return [...document.querySelectorAll("nav.nav .nav-item span")].map(s => s.textContent)`);
  console.log(`Pestañas encontradas: ${labels.length}`);
  for (let i = 0; i < labels.length; i++) {
    await run(`document.querySelectorAll(".toast button").forEach(b => b.click()); document.querySelectorAll("nav.nav .nav-item")[${i}].click();`);
    await sleep(TAB_WAIT_MS);
    const errors = await run(`
      const found = [...document.querySelectorAll(".pane:not([hidden]) .banner-error, .toast-error")].map(e => e.innerText.trim());
      if (document.body.innerText.includes("not allowed by ACL")) found.push("not allowed by ACL");
      return [...new Set(found)].filter(Boolean);
    `);
    if (errors.length) {
      failures.push({ tab: labels[i], errors });
      console.log(`✗ ${labels[i]}: ${errors.join(" | ")}`);
    } else {
      console.log(`✓ ${labels[i]}`);
    }
  }
} catch (err) {
  failures.push({ tab: "(arranque)", errors: [String(err)] });
  console.error(err);
} finally {
  if (session) await wd("DELETE", `/session/${session}`).catch(() => undefined);
  driver.kill();
}

if (failures.length) {
  console.error(`\n${failures.length} pestaña(s) con errores`);
  process.exit(1);
}
console.log("\nTodas las pestañas cargan sin errores");
