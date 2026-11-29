/**
 * Preferencias de interfaz de este equipo (modo sencillo/avanzado, avisos
 * ignorados, primer uso). Se guardan en localStorage: son comodidades de la
 * interfaz, no configuración del sistema. Todo acceso va protegido porque el
 * almacenamiento puede no estar disponible.
 */

export type UiMode = "simple" | "advanced";

export interface IgnoredWarning {
  key: string;
  text: string;
  reason: string;
  at: number;
}

/** system: sigue a GNOME · light/dark: forzado · gtk: colores del tema del escritorio */
export type ThemePref = "system" | "light" | "dark" | "gtk";

const KEYS = {
  theme: "admin-tasks.theme",
  mode: "admin-tasks.ui-mode",
  ignored: "admin-tasks.ignored-warnings",
  onboarded: "admin-tasks.onboarded",
};

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Sin almacenamiento: la preferencia dura solo esta sesión.
  }
}

export function getUiMode(): UiMode {
  return read(KEYS.mode) === "simple" ? "simple" : "advanced";
}

export function setUiMode(mode: UiMode): void {
  write(KEYS.mode, mode);
}

export function getIgnoredWarnings(): IgnoredWarning[] {
  try {
    const parsed = JSON.parse(read(KEYS.ignored) ?? "[]") as unknown;
    return Array.isArray(parsed) ? (parsed as IgnoredWarning[]).filter((w) => typeof w?.key === "string") : [];
  } catch {
    return [];
  }
}

export function setIgnoredWarnings(list: IgnoredWarning[]): void {
  write(KEYS.ignored, JSON.stringify(list));
}

export function isOnboarded(): boolean {
  return read(KEYS.onboarded) === "1";
}

export function setOnboarded(): void {
  write(KEYS.onboarded, "1");
}

export function getThemePref(): ThemePref {
  const v = read(KEYS.theme);
  return v === "light" || v === "dark" || v === "gtk" ? v : "system";
}

export function setThemePref(theme: ThemePref): void {
  write(KEYS.theme, theme);
  window.dispatchEvent(new CustomEvent("admin-tasks:theme", { detail: theme }));
}
