// Capturas de todas las vistas de la app COMPILADA (para revisar el diseño).
//   SCREENS_DIR=/ruta  WIDTHS=1280,900  pnpm test:screens
// Requisitos los mismos que smoke.mjs.

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const APP = process.env.APP ?? new URL("../src-tauri/target/release/admin-tasks", import.meta.url).pathname;
const DRIVER = process.env.TAURI_DRIVER ?? `${process.env.HOME}/.cargo/bin/tauri-driver`;
const OUT = process.env.SCREENS_DIR ?? new URL("../screens", import.meta.url).pathname;
const WIDTHS = (process.env.WIDTHS ?? "1280,900").split(",").map(Number);
const ONLY = process.env.ONLY?.split(",");
const THEME = process.env.THEME; // light | dark | gtk | system
const BASE = "http://127.0.0.1:4444";

async function wd(method, path, body) {
  const res = await fetch(`${BASE}${path}`, { method, headers: { "Content-Type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) });
  const json = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(`${method} ${path}: ${JSON.stringify(json.value ?? json)}`);
  return json.value;
}

const slug = (s) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

mkdirSync(OUT, { recursive: true });
const driver = spawn(DRIVER, [], { stdio: "ignore", env: { ...process.env, ADMIN_TASKS_E2E: "1" } });
let session;
try {
  for (let i = 0; i < 50; i++) {
    try {
      await wd("GET", "/status");
      break;
    } catch {
      await sleep(200);
    }
  }
  session = (await wd("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: APP } } } })).sessionId;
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
  await run(`localStorage.setItem("admin-tasks.onboarded","1"); localStorage.setItem("admin-tasks.ui-mode","advanced"); ${THEME ? `localStorage.setItem("admin-tasks.theme","${THEME}");` : ""} location.reload();`);
  await sleep(500);
  await ready();
  const labels = await run(`return [...document.querySelectorAll("nav.nav .nav-item span")].map(s => s.textContent)`);
  for (const width of WIDTHS) {
    await wd("POST", `/session/${session}/window/rect`, { width, height: 820 });
    await sleep(600);
    for (let i = 0; i < labels.length; i++) {
      if (ONLY && !ONLY.some((o) => slug(labels[i]).includes(o))) continue;
      await run(`document.querySelectorAll("nav.nav .nav-item")[${i}].click(); document.querySelector("main.content").scrollTop = 0;`);
      await sleep(Number(process.env.WAIT_MS ?? 2500));
      const png = await wd("GET", `/session/${session}/screenshot`);
      const file = `${OUT}/${width}-${String(i).padStart(2, "0")}-${slug(labels[i])}.png`;
      writeFileSync(file, Buffer.from(png, "base64"));
      console.log(file);
    }
  }
} catch (err) {
  console.error(err);
  process.exitCode = 1;
} finally {
  if (session) await wd("DELETE", `/session/${session}`).catch(() => undefined);
  driver.kill();
}
