// Mide el consumo real de la app COMPILADA (CPU y memoria PSS de la app y sus
// procesos WebKit) en varios escenarios: Inicio visible, Rendimiento visible y
// minimizada. Requisitos los mismos que smoke.mjs.
//
//   pnpm test:measure            (MEASURE_SECONDS=20 por escenario)

import { spawn } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const APP = process.env.APP ?? new URL("../src-tauri/target/release/admin-tasks", import.meta.url).pathname;
const DRIVER = process.env.TAURI_DRIVER ?? `${process.env.HOME}/.cargo/bin/tauri-driver`;
const BASE = "http://127.0.0.1:4444";
const SECONDS = Number(process.env.MEASURE_SECONDS ?? 20);
const TICKS = 100; // CLK_TCK en Linux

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

const read = (p) => {
  try {
    return readFileSync(p, "utf8");
  } catch {
    return "";
  }
};
const ppid = (pid) => Number(read(`/proc/${pid}/stat`).split(") ")[1]?.split(" ")[1] ?? 0);
const comm = (pid) => read(`/proc/${pid}/comm`).trim();
const cpuTicks = (pid) => {
  const f = read(`/proc/${pid}/stat`).split(") ")[1]?.split(" ") ?? [];
  // utime + stime + lo de los hijos ya terminados (apt, flatpak, journalctl…):
  // también es consumo de la app aunque el monitor del sistema no lo muestre.
  return Number(f[11] ?? 0) + Number(f[12] ?? 0) + Number(f[13] ?? 0) + Number(f[14] ?? 0);
};
const field = (pid, key) => Number(new RegExp(`^${key}:\\s+(\\d+)`, "m").exec(read(`/proc/${pid}/smaps_rollup`))?.[1] ?? 0) / 1024;
const pssMb = (pid) => field(pid, "Pss");
/** Memoria privada (USS): no depende de si hay otra instancia abierta. */
const ussMb = (pid) => field(pid, "Private_Clean") + field(pid, "Private_Dirty");

// Límites: si un cambio los supera, la medición falla (filtro de regresiones).
// Incluyen la CPU de los programas que lanza la app (apt, flatpak…): Inicio
// arranca la comprobación de actualizaciones, que cae dentro de la medición.
const BUDGETS = {
  "Inicio (visible)": { cpu: 10, uss: 140 },
  "Rendimiento (visible)": { cpu: 6.5, uss: 140 },
  "Red (visible)": { cpu: 3.5, uss: 145 },
  "Modos (visible)": { cpu: 2.5, uss: 145 },
  Minimizada: { cpu: 0.7, uss: 140 },
};
const over = [];

/** La app lanzada por este script y todos sus descendientes. */
function appTree() {
  const pids = readdirSync("/proc").filter((d) => /^\d+$/.test(d)).map(Number);
  const root = pids.filter((p) => read(`/proc/${p}/cmdline`).startsWith(APP)).sort((a, b) => b - a)[0];
  if (!root) return [];
  const tree = new Set([root]);
  for (let changed = true; changed; ) {
    changed = false;
    for (const p of pids) if (!tree.has(p) && tree.has(ppid(p))) (tree.add(p), (changed = true));
  }
  return [...tree];
}

async function measure(label) {
  const pids = appTree();
  const before = new Map(pids.map((p) => [p, cpuTicks(p)]));
  await sleep(SECONDS * 1000);
  let cpu = 0;
  let pss = 0;
  let uss = 0;
  const parts = [];
  for (const p of pids) {
    const c = ((cpuTicks(p) - (before.get(p) ?? 0)) / TICKS / SECONDS) * 100;
    const m = pssMb(p);
    const u = ussMb(p);
    cpu += c;
    pss += m;
    uss += u;
    parts.push(`${comm(p)} ${c.toFixed(1)}% ${u.toFixed(0)}MB`);
  }
  const b = BUDGETS[label];
  const bad = b && (cpu > b.cpu || uss > b.uss);
  if (bad) over.push(`${label}: CPU ${cpu.toFixed(1)} % (máx ${b.cpu}) · USS ${uss.toFixed(0)} MB (máx ${b.uss})`);
  console.log(`${bad ? "✗" : "✓"} ${label.padEnd(22)} CPU ${cpu.toFixed(1).padStart(5)} %   USS ${uss.toFixed(0).padStart(4)} MB   PSS ${pss.toFixed(0).padStart(4)} MB   (${parts.join(" · ")})`);
}

const driver = spawn(DRIVER, [], { stdio: ["ignore", "ignore", "inherit"], env: { ...process.env, ADMIN_TASKS_E2E: "1" } });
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
  await sleep(2000);
  await run(`localStorage.setItem("admin-tasks.onboarded","1"); localStorage.setItem("admin-tasks.ui-mode","advanced"); location.reload();`);
  await sleep(8000); // arranque y carga inicial de Inicio

  const go = async (name) => {
    await run(`[...document.querySelectorAll("nav.nav .nav-item")].find(b => b.textContent.includes(${JSON.stringify(name)}))?.click()`);
    await sleep(4000); // carga inicial de la vista
  };
  await measure("Inicio (visible)");
  await go("Rendimiento");
  await measure("Rendimiento (visible)");
  await go("Red");
  await measure("Red (visible)");
  await go("Modos");
  await measure("Modos (visible)");
  await go("Inicio");
  await wd("POST", `/session/${session}/window/minimize`, {});
  await sleep(3000);
  await measure("Minimizada");
} catch (err) {
  console.error(err);
  process.exitCode = 1;
} finally {
  if (session) await wd("DELETE", `/session/${session}`).catch(() => undefined);
  driver.kill();
}
if (over.length) {
  console.error(`\nSuperan el límite:\n${over.join("\n")}`);
  process.exitCode = 1;
}
