const LABELS: Record<string, string> = {
  active: "En ejecución",
  running: "En ejecución",
  activating: "Iniciando…",
  deactivating: "Deteniendo…",
  reloading: "Recargando…",
  inactive: "Detenido",
  exited: "Detenido",
  failed: "Error",
  restarting: "Reiniciando",
  paused: "En pausa",
  created: "Creado",
  dead: "Detenido",
};

const TONE: Record<string, string> = {
  active: "ok",
  running: "ok",
  activating: "warn",
  deactivating: "warn",
  reloading: "warn",
  restarting: "warn",
  paused: "warn",
  failed: "bad",
};

export function StatusPill({ state, label }: { state: string; label?: string }) {
  const tone = TONE[state] ?? "muted";
  return (
    <span className={`pill pill-${tone}`}>
      <span className="pill-dot" aria-hidden />
      {label ?? LABELS[state] ?? state}
    </span>
  );
}
