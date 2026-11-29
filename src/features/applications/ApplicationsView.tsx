import { AlertTriangle, CheckCircle2, Loader2, Lock, PackageX, RefreshCw, XCircle } from "lucide-react";
import { useDeferredValue, useMemo, useState } from "react";

import { api, type AppInfo, type AppOrigin, type TaskReport, type UninstallPlan } from "../../api";
import { ErrorBanner, Loading, PageHeader, SearchInput } from "../../components/Common";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { useWindowedRows } from "../../hooks/useWindowedRows";
import { SpacerRow } from "../../components/SpacerRow";
import { formatBytes } from "../../lib/format";

const ORIGIN: Record<AppOrigin, { label: string; tone: string }> = {
  apt: { label: "apt", tone: "pill-ok" },
  deb: { label: ".deb manual", tone: "pill-warn" },
  self: { label: "Se actualiza sola", tone: "pill-ok" },
  manual: { label: "Manual", tone: "pill-warn" },
  appimage: { label: "AppImage", tone: "pill-warn" },
  snap: { label: "Snap", tone: "pill-muted" },
  flatpak: { label: "Flatpak", tone: "pill-muted" },
};

type Filter = "all" | "stale" | AppOrigin;

const SIX_MONTHS = 180 * 86_400;

function age(epoch: number): string {
  if (!epoch) return "—";
  const days = Math.floor((Date.now() / 1000 - epoch) / 86_400);
  if (days < 1) return "hoy";
  if (days < 31) return `hace ${days} d`;
  if (days < 365) return `hace ${Math.round(days / 30)} meses`;
  return `hace ${(days / 365).toFixed(1)} años`;
}

const needsAttention = (a: AppInfo) => (a.origin === "deb" || a.origin === "manual" || a.origin === "appimage") || (a.updatedEpoch > 0 && Date.now() / 1000 - a.updatedEpoch > SIX_MONTHS && a.origin !== "apt");

export function ApplicationsView({ active }: { active: boolean }) {
  const { data, error, loading, refresh } = usePolling(api.applications.list, null, active);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [target, setTarget] = useState<AppInfo | null>(null);
  const q = useDeferredValue(query.trim().toLowerCase());

  const apps = data ?? [];
  const rows = useMemo(
    () =>
      apps
        .filter((a) => (filter === "all" ? true : filter === "stale" ? needsAttention(a) : a.origin === filter))
        .filter((a) => !q || `${a.name} ${a.package ?? ""} ${a.path}`.toLowerCase().includes(q))
        .sort((a, b) => b.sizeBytes - a.sizeBytes),
    [apps, filter, q],
  );
  // Cientos de aplicaciones: solo se pintan las filas a la vista.
  const rowsWindow = useWindowedRows(rows.length, active, 56);
  const count = (f: Filter) => apps.filter((a) => (f === "all" ? true : f === "stale" ? needsAttention(a) : a.origin === f)).length;
  const filters: { id: Filter; label: string }[] = [
    { id: "all", label: "Todas" },
    { id: "stale", label: "No se actualizan solas" },
    { id: "apt", label: "apt" },
    { id: "deb", label: ".deb manual" },
    { id: "snap", label: "Snap" },
    { id: "flatpak", label: "Flatpak" },
    { id: "self", label: "/opt (se actualizan solas)" },
    { id: "manual", label: "/opt (manual)" },
    { id: "appimage", label: "AppImage" },
  ];

  return (
    <section className="view">
      <PageHeader title="Aplicaciones" subtitle={`Todo lo que tienes instalado; desinstala sin dejar restos (${apps.length} apps, ${formatBytes(apps.reduce((s, a) => s + a.sizeBytes, 0))})`}>
        <SearchInput value={query} onChange={setQuery} placeholder="Buscar aplicación o paquete" />
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>

      <div className="chips">
        {filters.map((f) => (
          <button key={f.id} className={`chip ${filter === f.id ? "is-active" : ""}`} onClick={() => setFilter(f.id)}>
            {f.label} <span className="muted">{count(f.id)}</span>
          </button>
        ))}
      </div>

      <ErrorBanner error={error} />
      {loading && !data ? (
        <Loading label="Inventariando aplicaciones…" />
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Aplicación</th>
                <th>Versión</th>
                <th>Origen</th>
                <th>Actualizada</th>
                <th className="num">Tamaño</th>
                <th className="num">Desinstalar</th>
              </tr>
            </thead>
            <tbody ref={rowsWindow.ref}>
              {rowsWindow.padTop > 0 && <SpacerRow height={rowsWindow.padTop} />}
              {rows.slice(rowsWindow.start, rowsWindow.end).map((a) => {
                const stale = a.updatedEpoch > 0 && Date.now() / 1000 - a.updatedEpoch > SIX_MONTHS;
                return (
                  <tr data-row key={a.id}>
                    <td>
                      <strong>{a.name}</strong>
                      {a.leftoversBytes > 0 && <span className="tag tag-bad">restos {formatBytes(a.leftoversBytes)}</span>}
                      <div className="muted small ellipsis" title={a.advice}>
                        {a.advice}
                      </div>
                    </td>
                    <td className="mono small ellipsis" title={a.version ?? ""}>
                      {a.version ?? "—"}
                    </td>
                    <td>
                      <span className={`pill ${ORIGIN[a.origin].tone}`}>{ORIGIN[a.origin].label}</span>
                    </td>
                    <td className={stale && a.origin !== "apt" ? "warn-text small" : "small"}>{age(a.updatedEpoch)}</td>
                    <td className="num">{formatBytes(a.sizeBytes)}</td>
                    <td className="num">
                      {a.protected ? (
                        <span title={a.advice}>
                          <Lock size={15} className="muted" />
                        </span>
                      ) : (
                        <button className="icon-btn" title="Desinstalar sin dejar rastro" aria-label="Desinstalar sin dejar rastro" onClick={() => setTarget(a)}>
                          <PackageX size={16} />
                        </button>
                      )}
                    </td>
                  </tr>
                );
              })}
              {rowsWindow.padBottom > 0 && <SpacerRow height={rowsWindow.padBottom} />}
            </tbody>
          </table>
        </div>
      )}

      {target && (
        <UninstallModal
          app={target}
          onClose={(changed) => {
            setTarget(null);
            if (changed) void refresh();
          }}
        />
      )}
    </section>
  );
}

function UninstallModal({ app, onClose }: { app: AppInfo; onClose: (changed: boolean) => void }) {
  const toast = useToast();
  const { data: plan, error, loading } = usePolling<UninstallPlan>(() => api.applications.plan(app.id), null);
  const [excluded, setExcluded] = useState<Set<string>>(new Set());
  const [running, setRunning] = useState(false);
  const [reports, setReports] = useState<TaskReport[] | null>(null);

  const selected = (plan?.residues ?? []).filter((r) => !excluded.has(r.path));
  const total = app.sizeBytes + selected.reduce((s, r) => s + r.sizeBytes, 0);

  const toggle = (path: string) =>
    setExcluded((e) => {
      const n = new Set(e);
      if (n.has(path)) n.delete(path);
      else n.add(path);
      return n;
    });

  const run = async () => {
    setRunning(true);
    try {
      const r = await api.applications.uninstall(app.id, selected.map((x) => x.path));
      setReports(r);
      const freed = r.reduce((s, x) => s + x.freedBytes, 0);
      const failed = r.filter((x) => !x.ok).length;
      toast.push(failed ? "error" : "success", failed ? `${app.name}: hubo errores` : `${app.name} desinstalada`, freed ? `${formatBytes(freed)} liberados` : undefined);
    } catch (err) {
      notifyError(toast, err, "No se pudo desinstalar");
    } finally {
      setRunning(false);
    }
  };

  const footer = reports ? (
    <button className="btn btn-primary" onClick={() => onClose(true)}>
      Cerrar
    </button>
  ) : (
    <>
      <button className="btn" onClick={() => onClose(false)} disabled={running}>
        Cancelar
      </button>
      <button className="btn btn-danger" disabled={running || !plan || !!plan.blockedReason} onClick={() => void run()}>
        {running ? <Loader2 size={15} className="spin" /> : <PackageX size={15} />} Desinstalar {selected.length ? `y borrar ${selected.length} restos` : ""}
      </button>
    </>
  );

  return (
    <Modal open title={`Desinstalar ${app.name}`} onClose={() => !running && onClose(!!reports)} size="lg" footer={footer}>
      {loading && !plan && <Loading label="Buscando restos de la aplicación…" />}
      <ErrorBanner error={error} />
      {reports ? (
        <div className="findings">
          {reports.map((r, i) => (
            <div key={i} className={`finding ${r.ok ? "finding-pass" : "finding-high"}`}>
              <div className="finding-head static">
                {r.ok ? <CheckCircle2 size={16} className="ok-icon" /> : <XCircle size={16} className="warn-text" />}
                <div className="finding-title">
                  <strong>{r.message}</strong>
                  {r.freedBytes > 0 && <span className="muted small">{formatBytes(r.freedBytes)} liberados</span>}
                </div>
              </div>
              {r.output && !r.ok && <pre className="log-box small-box">{r.output}</pre>}
            </div>
          ))}
        </div>
      ) : plan ? (
        <>
          {plan.blockedReason && (
            <div className="banner banner-error">
              <AlertTriangle size={16} /> {plan.blockedReason}
            </div>
          )}
          {plan.running && (
            <div className="banner banner-warn">
              <AlertTriangle size={16} /> La aplicación está abierta: ciérrala antes de desinstalarla.
            </div>
          )}
          <div className="card">
            <strong>1. Desinstalar</strong>
            <p className="mono small">{plan.mainAction}</p>
            {plan.aptRemovals.length > 1 && <p className="small">apt eliminará también: {plan.aptRemovals.filter((p) => p !== app.package).join(", ")}</p>}
            {plan.needsPassword && <p className="muted small">Pedirá tu contraseña una vez (polkit).</p>}
          </div>
          <div>
            <strong>2. Restos encontrados</strong>{" "}
            <span className="muted small">Desmarca lo que quieras conservar (por ejemplo, configuración si vas a reinstalarla).</span>
          </div>
          {plan.residues.length === 0 ? (
            <p className="muted">No se encontraron restos en tu carpeta personal ni repositorios propios.</p>
          ) : (
            <div className="cleanup-list">
              {plan.residues.map((r) => (
                <label key={r.path} className={`cleanup-item ${excluded.has(r.path) ? "" : "is-checked"}`}>
                  <input type="checkbox" checked={!excluded.has(r.path)} onChange={() => toggle(r.path)} disabled={running} />
                  <div className="cleanup-text">
                    <strong className="mono small">{r.path}</strong>
                    <span className="muted small">{r.kind}</span>
                  </div>
                  <span className={`risk-tag ${r.system ? "risk-moderate" : "risk-safe"}`}>{r.system ? "sistema" : "tu carpeta"}</span>
                  <span className="cleanup-size">{r.sizeBytes ? formatBytes(r.sizeBytes) : "—"}</span>
                </label>
              ))}
            </div>
          )}
          <p className="big-number">{formatBytes(total)}</p>
          <p className="muted small">espacio aproximado que se liberará</p>
        </>
      ) : null}
    </Modal>
  );
}
