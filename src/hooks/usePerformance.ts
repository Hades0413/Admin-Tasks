import { listen } from "@tauri-apps/api/event";
import { useEffect, useSyncExternalStore } from "react";

import { api, PERFORMANCE_EVENT, PERFORMANCE_LITE_EVENT, type PerformanceSample } from "../api";

const MAX_SAMPLES = 120;

/** Lo mínimo que llega sin gráficas a la vista (pie del menú). */
export type LiteSample = Pick<PerformanceSample, "timestampMs" | "cpuTotal" | "memUsed" | "memTotal">;

/**
 * Almacén único de muestras de rendimiento (fuera de React). Solo se repintan
 * los componentes suscritos. Con Rendimiento o Procesos a la vista llegan
 * muestras completas cada segundo; si no, solo CPU y RAM cada 2 s (`latest`).
 */
let samples: PerformanceSample[] = [];
let latest: LiteSample | undefined;
const listeners = new Set<() => void>();
let started = false;

const notify = () => listeners.forEach((fn) => fn());

/** Historial completo desde el backend (al empezar y al abrir las gráficas). */
function reseed() {
  void api.system
    .performanceHistory()
    .then((history) => {
      samples = history.slice(-MAX_SAMPLES);
      latest = samples.at(-1) ?? latest;
      notify();
    })
    .catch(() => undefined);
}

function start() {
  if (started) return;
  started = true;
  reseed();
  void listen<PerformanceSample>(PERFORMANCE_EVENT, ({ payload }) => {
    const next = samples.length >= MAX_SAMPLES ? samples.slice(samples.length - MAX_SAMPLES + 1) : samples.slice();
    next.push(payload);
    samples = next;
    latest = payload;
    notify();
  }).catch(() => undefined);
  void listen<LiteSample>(PERFORMANCE_LITE_EVENT, ({ payload }) => {
    latest = payload;
    notify();
  }).catch(() => undefined);
}

function subscribe(fn: () => void) {
  start();
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

const noSubscribe = () => () => undefined;
const getSamples = () => samples;
const getLatest = () => latest;

/** Historial de muestras completas; con `live = false` no se repinta con cada muestra. */
export function usePerformance(live = true): PerformanceSample[] {
  // Al volver a las gráficas, recuperar lo que se muestreó mientras no se veían.
  useEffect(() => {
    if (live && started) reseed();
  }, [live]);
  return useSyncExternalStore(live ? subscribe : noSubscribe, getSamples);
}

/** Última CPU/RAM; con `live = false` no se repinta con cada muestra. */
export function useLatestSample(live = true): LiteSample | undefined {
  return useSyncExternalStore(live ? subscribe : noSubscribe, getLatest);
}
