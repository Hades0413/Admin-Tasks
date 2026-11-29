import { FileText, Gamepad2, Layers, Loader2, Play, RotateCw, ShieldAlert, Sparkles, Square, User } from "lucide-react";
import { useDeferredValue, useMemo, useState } from "react";

import { api, ApiError, errorMessage, type DevService, type ServiceAction } from "../../api";
import { ErrorBanner, Loading, PageHeader, SearchInput } from "../../components/Common";
import { LogViewer } from "../../components/LogViewer";
import { StatusPill } from "../../components/StatusPill";
import { Switch } from "../../components/Switch";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const REFRESH_MS = 5000;

const ACTION_DONE: Record<ServiceAction, string> = {
  start: "iniciado",
  stop: "detenido",
  restart: "reiniciado",
  enable: "habilitado al arranque",
  disable: "deshabilitado al arranque",
};

const isRunning = (s: DevService) => ["active", "activating", "reloading"].includes(s.activeState);
const isEnabled = (s: DevService) => ["enabled", "enabled-runtime", "alias", "linked"].includes(s.unitFileState ?? "");
const canToggleBoot = (s: DevService) => ["enabled", "disabled", "enabled-runtime"].includes(s.unitFileState ?? "");

export function DevServicesView({ active, onOpenModes }: { active: boolean; onOpenModes: () => void }) {
  const toast = useToast();
  const { data, error, loading, mutate, refresh } = usePolling(api.devServices.list, REFRESH_MS, active);
  const [busy, setBusy] = useState<Record<string, ServiceAction>>({});
  const [query, setQuery] = useState("");
  const [showMissing, setShowMissing] = useState(false);
  const [category, setCategory] = useState<string | null>(null);
  const deferredQuery = useDeferredValue(query.trim().toLowerCase());
  const [logsFor, setLogsFor] = useState<DevService | null>(null);

  const services = data ?? [];
  const categories = useMemo(() => [...new Set(services.map((s) => s.category))], [services]);
  const installedCount = services.filter((s) => s.installed).length;
  const runningCount = services.filter(isRunning).length;

  const grouped = useMemo(() => {
    const visible = services.filter(
      (s) =>
        (showMissing || s.installed) &&
        (!category || s.category === category) &&
        (!deferredQuery ||
          s.name.toLowerCase().includes(deferredQuery) ||
          (s.unit ?? "").includes(deferredQuery) ||
          s.ports.some((p) => String(p) === deferredQuery)),
    );
    const map = new Map<string, DevService[]>();
    for (const s of visible) map.set(s.category, [...(map.get(s.category) ?? []), s]);
    return [...map.entries()];
  }, [services, showMissing, category, deferredQuery]);

  const run = async (service: DevService, action: ServiceAction): Promise<boolean> => {
    setBusy((b) => ({ ...b, [service.id]: action }));
    try {
      const updated = await api.devServices.action(service.id, action);
      mutate((prev) => prev?.map((s) => (s.id === updated.id ? updated : s)));
      toast.push("success", `${service.name} ${ACTION_DONE[action]}`);
      return true;
    } catch (err) {
      const rejected = err instanceof ApiError && err.kind === "authRejected";
      toast.push(rejected ? "info" : "error", rejected ? "Acción cancelada" : `No se pudo completar en ${service.name}`, rejected ? undefined : errorMessage(err));
      void refresh();
      return false;
    } finally {
      setBusy(({ [service.id]: _, ...rest }) => rest);
    }
  };

  /** Detiene en serie los servicios en marcha de una categoría (polkit recuerda la autorización unos minutos). */
  const stopCategory = async (items: DevService[]) => {
    for (const s of items.filter(isRunning)) {
      if (!(await run(s, "stop"))) break;
    }
  };

  return (
    <section className="view">
      <PageHeader
        title="Servicios de desarrollo"
        subtitle={
          `Bases de datos y herramientas para programar: arráncalas solo cuando las necesites${data ? ` (${runningCount} en marcha de ${installedCount} instalados)` : ""}`
        }
      >
        <SearchInput value={query} onChange={setQuery} placeholder="Buscar servicio, unidad o puerto" />
        <Switch checked={showMissing} onChange={setShowMissing} label="Mostrar no instalados" />
      </PageHeader>

      <div className="chips" role="tablist" aria-label="Categorías">
        <button className={`chip ${category === null ? "is-active" : ""}`} onClick={() => setCategory(null)}>
          Todas
        </button>
        {categories.map((c) => (
          <button key={c} className={`chip ${category === c ? "is-active" : ""}`} onClick={() => setCategory(c)}>
            {c}
          </button>
        ))}
      </div>

      <div className="profiles">
        <span className="profiles-label">
          <Layers size={15} /> Modos (juego, desarrollo…) y perfiles de servicios
        </span>
        <button className="profile-btn" onClick={onOpenModes}>
          <Gamepad2 size={15} /> Abrir Modos
        </button>
      </div>

      <p className="hint">
        Las acciones sobre servicios del sistema piden tu contraseña con el diálogo de polkit de Ubuntu. La aplicación nunca ve ni guarda la contraseña.
      </p>

      <ErrorBanner error={error} />
      {loading && !data && <Loading />}

      {grouped.map(([cat, items]) => (
        <div key={cat} className="service-group">
          <div className="group-header">
            <h2>{cat}</h2>
            {items.some(isRunning) && (
              <button className="btn btn-small" onClick={() => void stopCategory(items)} disabled={items.some((s) => busy[s.id])}>
                <Square size={13} /> Detener los activos
              </button>
            )}
          </div>
          <div className="service-grid">
            {items.map((s) => (
              <ServiceCard key={s.id} service={s} busy={busy[s.id]} onAction={(a) => void run(s, a)} onLogs={() => setLogsFor(s)} />
            ))}
          </div>
        </div>
      ))}

      {logsFor?.unit && (
        <LogViewer
          title={`${logsFor.name} (${logsFor.unit})`}
          fetch={(n) => api.logs.service(logsFor.unit!, logsFor.scope, n)}
          onClose={() => setLogsFor(null)}
        />
      )}
    </section>
  );
}

function ServiceCard({ service: s, busy, onAction, onLogs }: { service: DevService; busy?: ServiceAction; onAction: (a: ServiceAction) => void; onLogs: () => void }) {
  const running = isRunning(s);
  const disabled = !s.installed || busy !== undefined;

  return (
    <article className={`service-card ${!s.installed ? "is-missing" : ""} ${running ? "is-running" : ""}`}>
      <header>
        <div>
          <h3>{s.name}</h3>
          <span className="mono muted small">
            {s.unit ?? "no instalado"}
            {s.autoDetected && (
              <span className="tag tag-accent" title="Detectado automáticamente en este equipo (no está en el catálogo)">
                <Sparkles size={11} /> detectado
              </span>
            )}
            {s.scope === "user" && (
              <span className="tag" title="Servicio de usuario: no requiere contraseña">
                <User size={11} /> usuario
              </span>
            )}
          </span>
        </div>
        {busy ? (
          <span className="pill pill-warn">
            <Loader2 size={12} className="spin" /> {busy === "stop" ? "Deteniendo…" : busy === "start" ? "Iniciando…" : "Aplicando…"}
          </span>
        ) : s.installed ? (
          <StatusPill state={s.activeState} />
        ) : (
          <span className="pill pill-muted">No instalado</span>
        )}
      </header>

      <p className="service-desc">{s.description}</p>

      {(s.ports.length > 0 || s.riskNote) && (
        <div className="service-meta">
          {s.ports.map((p) => (
            <span key={p} className="port">
              :{p}
            </span>
          ))}
          {s.riskNote && (
            <span className="risk" title={s.riskNote}>
              <ShieldAlert size={13} /> {s.riskNote}
            </span>
          )}
        </div>
      )}

      <footer>
        <div className="btn-group">
          {running ? (
            <button className="btn btn-small" disabled={disabled} onClick={() => onAction("stop")}>
              <Square size={13} /> Detener
            </button>
          ) : (
            <button className="btn btn-small btn-primary" disabled={disabled} onClick={() => onAction("start")}>
              <Play size={13} /> Iniciar
            </button>
          )}
          <button className="btn btn-small" disabled={disabled || !running} onClick={() => onAction("restart")} title="Reiniciar">
            <RotateCw size={13} />
          </button>
          <button className="btn btn-small" disabled={!s.installed} onClick={onLogs} title="Ver logs">
            <FileText size={13} />
          </button>
        </div>
        <Switch
          checked={isEnabled(s)}
          disabled={disabled || !canToggleBoot(s)}
          onChange={(on) => onAction(on ? "enable" : "disable")}
          label={canToggleBoot(s) || !s.unitFileState ? "Al iniciar" : `Al iniciar (${s.unitFileState})`}
        />
      </footer>
    </article>
  );
}
