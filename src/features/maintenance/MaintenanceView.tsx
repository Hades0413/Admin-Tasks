import {
  AlertCircle,
  CheckCircle2,
  Download,
  HardDrive,
  Info,
  Loader2,
  MemoryStick,
  RefreshCw,
  Scissors,
  Sparkles,
  Wrench,
  XCircle,
  type LucideIcon,
} from "lucide-react";
import { useMemo, useState } from "react";

import { api, ApiError, errorMessage, PROGRESS_EVENT, type CleanupItem, type DiagStatus, type TaskReport } from "../../api";
import { ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { useToast } from "../../components/Toast";
import { useEvent } from "../../hooks/useEvent";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";

type Tab = "cleanup" | "diagnostics" | "optimize";

const RISK_LABEL = { safe: "Seguro", moderate: "Se regenera", careful: "Cuidado" } as const;

export function MaintenanceView({ active }: { active: boolean }) {
  const [tab, setTab] = useState<Tab>("cleanup");
  const [details, setDetails] = useState<TaskReport[] | null>(null);
  return (
    <section className="view">
      <PageHeader title="Mantenimiento" subtitle="Libera espacio y repara problemas comunes de forma segura">
        <div className="segmented" role="tablist">
          <button className={tab === "cleanup" ? "is-active" : ""} onClick={() => setTab("cleanup")}>
            Limpieza
          </button>
          <button className={tab === "diagnostics" ? "is-active" : ""} onClick={() => setTab("diagnostics")}>
            Diagnóstico
          </button>
          <button className={tab === "optimize" ? "is-active" : ""} onClick={() => setTab("optimize")}>
            Optimización
          </button>
        </div>
      </PageHeader>
      <p className="hint">
        Las tareas del sistema piden tu contraseña una sola vez por lote (polkit). Solo se ejecuta una lista cerrada de operaciones: la app nunca lanza comandos arbitrarios como root.
      </p>
      <div hidden={tab !== "cleanup"}>
        <CleanupPanel active={active && tab === "cleanup"} onDetails={setDetails} />
      </div>
      {tab === "diagnostics" && <DiagnosticsPanel active={active} onGoCleanup={() => setTab("cleanup")} onDetails={setDetails} />}
      {tab === "optimize" && <OptimizePanel onDetails={setDetails} />}
      <ReportsModal reports={details} onClose={() => setDetails(null)} />
    </section>
  );
}

// ───────────────────────── Limpieza ─────────────────────────

function CleanupPanel({ active, onDetails }: { active: boolean; onDetails: (r: TaskReport[]) => void }) {
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.maintenance.scanCleanup, null, active);
  const [selected, setSelected] = useState<Set<string> | null>(null);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<TaskReport[]>([]);
  const [confirm, setConfirm] = useState(false);

  useEvent<TaskReport>(PROGRESS_EVENT, (r) => setProgress((p) => [...p, r]), running);

  const items = data ?? [];
  const chosen = selected ?? new Set(items.filter((i) => i.defaultSelected).map((i) => i.id));
  const groups = useMemo(() => {
    const map = new Map<string, CleanupItem[]>();
    for (const i of items) map.set(i.group, [...(map.get(i.group) ?? []), i]);
    return [...map.entries()];
  }, [items]);

  const total = items.filter((i) => chosen.has(i.id)).reduce((acc, i) => acc + (i.sizeBytes ?? 0), 0);
  const careful = items.filter((i) => chosen.has(i.id) && i.risk === "careful");
  const needsRoot = items.some((i) => chosen.has(i.id) && i.requiresRoot);

  const toggle = (id: string) => {
    const next = new Set(chosen);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setSelected(next);
  };

  const run = async () => {
    setConfirm(false);
    setRunning(true);
    setProgress([]);
    try {
      const reports = await api.maintenance.runCleanup([...chosen]);
      const freed = reports.reduce((acc, r) => acc + r.freedBytes, 0);
      const failed = reports.filter((r) => !r.ok).length;
      toast.push(failed ? "error" : "success", `Limpieza completada: ${formatBytes(freed)} liberados`, failed ? `${failed} tareas con errores` : undefined);
      onDetails(reports);
      await refresh();
    } catch (err) {
      const rejected = err instanceof ApiError && err.kind === "authRejected";
      toast.push(rejected ? "info" : "error", rejected ? "Limpieza cancelada" : "Error en la limpieza", rejected ? undefined : errorMessage(err));
    } finally {
      setRunning(false);
    }
  };

  return (
    <>
      <div className="cleanup-summary card">
        <div>
          <span className="muted small">Seleccionado</span>
          <strong className="big-number">{formatBytes(total)}</strong>
          <span className="muted small">
            {chosen.size} elementos{needsRoot ? " · incluye tareas del sistema" : ""}
          </span>
        </div>
        <div className="btn-group">
          <button className="btn" onClick={() => void refresh()} disabled={running || loading}>
            <RefreshCw size={15} /> Volver a calcular
          </button>
          <button className="btn btn-primary" disabled={running || chosen.size === 0} onClick={() => (careful.length ? setConfirm(true) : void run())}>
            {running ? <Loader2 size={15} className="spin" /> : <Sparkles size={15} />}
            {running ? "Limpiando…" : "Limpiar ahora"}
          </button>
        </div>
      </div>

      {running && (
        <div className="progress-log">
          {progress.length === 0 && <span className="muted">Preparando… (si incluye tareas del sistema, autoriza en el diálogo de contraseña)</span>}
          {progress.map((r, i) => (
            <div key={i} className={r.ok ? "" : "warn-text"}>
              {r.ok ? <CheckCircle2 size={14} className="ok-icon" /> : <XCircle size={14} />} {r.message}
              {r.freedBytes > 0 && <span className="muted"> · {formatBytes(r.freedBytes)}</span>}
            </div>
          ))}
        </div>
      )}

      <ErrorBanner error={error} />
      {loading && !data && <Loading label="Calculando espacio recuperable… (puede tardar unos segundos)" />}

      {groups.map(([group, list]) => (
        <div key={group} className="service-group">
          <div className="group-header">
            <h2>{group}</h2>
            <span className="muted small">{formatBytes(list.reduce((a, i) => a + (i.sizeBytes ?? 0), 0))}</span>
          </div>
          <div className="cleanup-list">
            {list.map((i) => (
              <label key={i.id} className={`cleanup-item ${chosen.has(i.id) ? "is-checked" : ""}`}>
                <input type="checkbox" checked={chosen.has(i.id)} onChange={() => toggle(i.id)} disabled={running} />
                <div className="cleanup-text">
                  <strong>{i.title}</strong>
                  <span className="muted small">{i.description}</span>
                  {i.note && <span className="muted small">{i.note}</span>}
                </div>
                <span className={`risk-tag risk-${i.risk}`}>{RISK_LABEL[i.risk]}</span>
                <span className="cleanup-size">{i.sizeBytes === null ? "—" : formatBytes(i.sizeBytes)}</span>
              </label>
            ))}
          </div>
        </div>
      ))}

      <ConfirmDialog
        open={confirm}
        title="Hay elementos irreversibles"
        confirmLabel="Limpiar de todos modos"
        danger
        onConfirm={() => void run()}
        onCancel={() => setConfirm(false)}
      >
        <p>Vas a borrar elementos marcados como «Cuidado»:</p>
        <ul>
          {careful.map((c) => (
            <li key={c.id}>
              <strong>{c.title}</strong> — {c.description}
            </li>
          ))}
        </ul>
      </ConfirmDialog>
    </>
  );
}

// ───────────────────────── Diagnóstico ─────────────────────────

const DIAG_ICON: Record<DiagStatus, LucideIcon> = { ok: CheckCircle2, info: Info, warning: AlertCircle, error: XCircle };

function DiagnosticsPanel({ active, onGoCleanup, onDetails }: { active: boolean; onGoCleanup: () => void; onDetails: (r: TaskReport[]) => void }) {
  const { data, error, loading, refresh } = usePolling(api.maintenance.diagnostics, null, active);
  const runAction = useRootAction(onDetails);
  const problems = (data ?? []).filter((d) => d.status === "warning" || d.status === "error").length;

  return (
    <>
      <div className="toolbar">
        <span className={problems ? "warn-text" : "ok-text"}>
          {data ? (problems ? `${problems} aspectos a revisar` : "Todo en orden") : ""}
        </span>
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} /> Volver a comprobar
        </button>
      </div>
      <ErrorBanner error={error} />
      {loading && !data && <Loading label="Comprobando el sistema…" />}
      <div className="findings">
        {(data ?? []).map((d) => {
          const Icon = DIAG_ICON[d.status];
          return (
            <article key={d.id} className={`finding diag-${d.status}`}>
              <div className="finding-head static">
                <Icon size={18} className={`diag-icon diag-icon-${d.status}`} />
                <div className="finding-title">
                  <strong>{d.title}</strong>
                  <span className="muted small">{d.summary}</span>
                </div>
                {d.action && (
                  <button
                    className="btn btn-small"
                    disabled={runAction.busy !== null}
                    onClick={() => (d.action === "cleanup" ? onGoCleanup() : void runAction.run(d.action!, d.actionLabel ?? d.action!).then(() => refresh()))}
                  >
                    {runAction.busy === d.action ? <Loader2 size={13} className="spin" /> : <Wrench size={13} />} {d.actionLabel}
                  </button>
                )}
              </div>
              {d.details.length > 0 && (
                <ul className="details finding-body">
                  {d.details.map((x) => (
                    <li key={x} className="mono small">
                      {x}
                    </li>
                  ))}
                </ul>
              )}
            </article>
          );
        })}
      </div>
    </>
  );
}

// ───────────────────────── Optimización ─────────────────────────

const OPTIMIZATIONS: { action: string; title: string; description: string; icon: LucideIcon; warn?: string }[] = [
  { action: "system-update", title: "Actualizar el sistema", description: "apt update + upgrade, y también Snap y Flatpak. Puede tardar varios minutos.", icon: Download },
  { action: "dpkg-repair", title: "Reparar paquetes", description: "dpkg --configure -a y apt install -f, por si una instalación se quedó a medias.", icon: Wrench },
  { action: "fstrim", title: "TRIM de SSD", description: "Informa al SSD de los bloques libres; mantiene su rendimiento de escritura.", icon: HardDrive },
  { action: "reset-failed", title: "Limpiar servicios fallidos", description: "Reinicia el contador de servicios en estado «failed» (systemctl reset-failed).", icon: RefreshCw },
  {
    action: "drop-caches",
    title: "Vaciar la caché de RAM",
    description: "Libera la caché de disco del kernel.",
    icon: MemoryStick,
    warn: "Normalmente es innecesario y empeora el rendimiento un rato: Linux libera esa memoria solo cuando hace falta.",
  },
];

function OptimizePanel({ onDetails }: { onDetails: (r: TaskReport[]) => void }) {
  const runAction = useRootAction(onDetails);
  const [confirm, setConfirm] = useState<(typeof OPTIMIZATIONS)[number] | null>(null);
  return (
    <>
      <div className="service-grid">
        {OPTIMIZATIONS.map((o) => (
          <article key={o.action} className="service-card">
            <header>
              <h3>
                <o.icon size={16} /> {o.title}
              </h3>
            </header>
            <p className="service-desc">{o.description}</p>
            {o.warn && <p className="risk">{o.warn}</p>}
            <footer>
              <span />
              <button className="btn btn-small btn-primary" disabled={runAction.busy !== null} onClick={() => (o.warn ? setConfirm(o) : void runAction.run(o.action, o.title))}>
                {runAction.busy === o.action ? <Loader2 size={13} className="spin" /> : <Scissors size={13} />}
                {runAction.busy === o.action ? "En curso…" : "Ejecutar"}
              </button>
            </footer>
          </article>
        ))}
      </div>
      <ConfirmDialog
        open={confirm !== null}
        title={confirm?.title ?? ""}
        confirmLabel="Ejecutar igualmente"
        onConfirm={() => {
          const o = confirm;
          setConfirm(null);
          if (o) void runAction.run(o.action, o.title);
        }}
        onCancel={() => setConfirm(null)}
      >
        <p>{confirm?.warn}</p>
      </ConfirmDialog>
    </>
  );
}

/** Ejecuta una acción de mantenimiento con su feedback estándar. */
function useRootAction(onDetails: (r: TaskReport[]) => void) {
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const run = async (action: string, label: string) => {
    setBusy(action);
    try {
      const report = await api.maintenance.action(action);
      toast.push(report.ok ? "success" : "error", report.message, report.output ? "Pulsa para ver el detalle en la ventana de resultados" : undefined);
      if (report.output) onDetails([report]);
    } catch (err) {
      const rejected = err instanceof ApiError && err.kind === "authRejected";
      toast.push(rejected ? "info" : "error", rejected ? `${label}: cancelado` : `${label}: error`, rejected ? undefined : errorMessage(err));
    } finally {
      setBusy(null);
    }
  };
  return { busy, run };
}

function ReportsModal({ reports, onClose }: { reports: TaskReport[] | null; onClose: () => void }) {
  const freed = (reports ?? []).reduce((a, r) => a + r.freedBytes, 0);
  return (
    <Modal open={reports !== null} title="Resultado" onClose={onClose} size="lg" footer={<button className="btn btn-primary" onClick={onClose}>Cerrar</button>}>
      {freed > 0 && <p className="big-number ok-text">{formatBytes(freed)} liberados</p>}
      <div className="findings">
        {(reports ?? []).map((r, i) => (
          <details key={i} className={`finding ${r.ok ? "finding-pass" : "finding-high"}`} open={!r.ok && !!r.output}>
            <summary className="finding-head">
              {r.ok ? <CheckCircle2 size={16} className="ok-icon" /> : <XCircle size={16} className="warn-text" />}
              <div className="finding-title">
                <strong>{r.message}</strong>
                {r.freedBytes > 0 && <span className="muted small">{formatBytes(r.freedBytes)}</span>}
              </div>
            </summary>
            {r.output && <pre className="log-box small-box">{r.output}</pre>}
          </details>
        ))}
      </div>
    </Modal>
  );
}
