import type { DesktopAppearance } from "../api";
import type { ThemePref } from "./prefs";

/** Variables de color que se sobrescriben con el tema GTK. */
const GTK_VARS = ["--bg", "--surface", "--surface-2", "--sidebar", "--fg", "--muted", "--line", "--line-strong", "--accent", "--accent-fg", "--accent-soft", "--selected", "--hover", "--ok", "--warn", "--bad", "--info", "--ok-bg", "--warn-bg", "--bad-bg", "--info-bg"];

/** "#rrggbb" / "#rgb" / "rgb(a)(…)" → [r, g, b] (0-255). */
function rgb(color: string): [number, number, number] | null {
  const c = color.trim();
  const hex = c.match(/^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i)?.[1];
  if (hex) {
    const h = hex.length === 3 ? hex.split("").map((x) => x + x).join("") : hex.slice(0, 6);
    return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
  }
  const nums = c.match(/^rgba?\(([^)]+)\)$/i)?.[1]?.split(",").map((n) => parseFloat(n));
  return nums && nums.length >= 3 && nums.slice(0, 3).every((n) => Number.isFinite(n)) ? [nums[0]!, nums[1]!, nums[2]!] : null;
}

const alpha = (color: string, a: number) => {
  const v = rgb(color);
  return v ? `rgba(${v[0]}, ${v[1]}, ${v[2]}, ${a})` : color;
};

/** Mezcla dos colores (t = 0 → a, t = 1 → b). */
function mix(a: string, b: string, t: number): string {
  const x = rgb(a);
  const y = rgb(b);
  if (!x || !y) return a;
  const m = x.map((v, i) => Math.round(v + (y[i]! - v) * t));
  return `rgb(${m[0]}, ${m[1]}, ${m[2]})`;
}

function isDark(color: string): boolean {
  const v = rgb(color);
  if (!v) return true;
  const [r, g, b] = v.map((c) => c / 255) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5;
}

/** Aplica el tema elegido a la interfaz. */
export function applyTheme(pref: ThemePref, desktop: DesktopAppearance | null): void {
  const root = document.documentElement;
  for (const v of GTK_VARS) root.style.removeProperty(v);

  if (pref === "light" || pref === "dark") {
    root.dataset.theme = pref;
    return;
  }
  const systemDark = desktop ? desktop.colorScheme === "prefer-dark" : window.matchMedia("(prefers-color-scheme: dark)").matches;
  const c = desktop?.colors ?? {};
  const bg = c["theme_bg_color"];
  const fg = c["theme_fg_color"];
  if (pref !== "gtk" || !bg || !fg) {
    // «Sistema» (o tema GTK sin colores legibles): claro u oscuro según GNOME
    root.dataset.theme = systemDark ? "dark" : "light";
    return;
  }
  const dark = isDark(bg);
  root.dataset.theme = dark ? "dark" : "light";
  const base = c["theme_base_color"] ?? bg;
  const accent = c["theme_selected_bg_color"] ?? (dark ? "#5b8def" : "#2563eb");
  const borders = c["borders"] ?? mix(bg, fg, 0.15);
  const ok = c["success_color"] ?? (dark ? "#5fd193" : "#0f7b45");
  const warn = c["warning_color"] ?? (dark ? "#f0c050" : "#9a6300");
  const bad = c["error_color"] ?? (dark ? "#ff8a7a" : "#c42b1c");
  const set = (k: string, v: string) => root.style.setProperty(k, v);
  set("--bg", bg);
  set("--surface", base);
  set("--surface-2", mix(base, fg, 0.06));
  set("--sidebar", c["theme_unfocused_base_color"] ?? mix(bg, fg, 0.04));
  set("--fg", fg);
  set("--muted", c["theme_unfocused_fg_color"] ?? mix(fg, bg, 0.4));
  set("--line", mix(base, fg, 0.12));
  set("--line-strong", mix(borders, fg, 0.25));
  set("--accent", accent);
  set("--accent-fg", c["theme_selected_fg_color"] ?? (isDark(accent) ? "#ffffff" : "#111111"));
  set("--accent-soft", alpha(accent, 0.18));
  set("--selected", alpha(accent, 0.28));
  set("--hover", dark ? "rgba(255, 255, 255, 0.06)" : "rgba(0, 0, 0, 0.05)");
  set("--ok", ok);
  set("--warn", warn);
  set("--bad", bad);
  set("--info", accent);
  set("--ok-bg", alpha(ok, 0.15));
  set("--warn-bg", alpha(warn, 0.15));
  set("--bad-bg", alpha(bad, 0.15));
  set("--info-bg", alpha(accent, 0.15));
}
