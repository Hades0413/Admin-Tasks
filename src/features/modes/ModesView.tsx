import { BellOff, Code, Feather, Gamepad2, Layers, Loader2, Network, Power, RefreshCw, RotateCcw, Search, ServerCog, Undo2, Zap, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";

import { api, errorMessage, type AppCategory, type AppStatus, type ModePreview, type Profile, type TaskReport } from "../../api";
import { EmptyState, ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { Switch } from "../../components/Switch";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { formatDateTime } from "../../lib/format";

const ICONS: Record<string, LucideIcon> = { gamepad: Gamepad2, feather: Feather, code: Code, network: Network, power: Power, zap: Zap };
const CATEGORY_LABEL: Record<AppCategory, string> = { game: "Juegos", dev: "Desarrollo", general: "General" };
const POWER_LABEL: Record<string, string> = { performance: "Rendimiento", balanced: "Equilibrado", "power-saver": "Ahorro" };

/** Petición de vista previa que llega desde la bandeja del sistema. */
export type PreviewRequest = { id: string; nonce: number } | null;

export function ModesView({ active, previewRequest }: { active: boolean; previewRequest: PreviewRequest }) {
  const toast = useToast();
  const { data: profiles, error: profilesError } = usePolling(api.profiles.list, null, active);
  const { data: current, refresh: refreshCurrent } = usePolling(api.modes.current, 10_000, active);
  const { data: apps, error: appsError, loading: appsLoading, refresh: refreshApps, mutate: setApps } = usePolling(api.modes.apps, 10_000, active);
  const [preview, setPreview] = useState<ModePreview | null>(null);
  const [loadingPreview, setLoadingPreview] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [stuck, setStuck] = useState<AppStatus[]>([]);
  const [results, setResults] = useState<{ title: string; reports: TaskReport[] } | null>(null);

  const openPreview = async (id: string) => {
    setLoadingPreview(id);
    try {
      setPreview(await api.modes.preview(id));
    } catch (err) {
      toast.push("error", "No se pudo preparar el modo", errorMessage(err));
    } finally {
      setLoadingPreview(null);
    }
  };

  // Desde la bandeja: abrir directamente la vista previa del modo pedido.
  useEffect(() => {
    if (previewRequest) void openPreview(previewRequest.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [previewRequest?.nonce]);

  const finish = async (title: string, reports: TaskReport[]) => {
    const failedApps = reports.filter((r) => !r.ok && r.task.startsWith("app:")).map((r) => r.task.slice(4));
    const otherFailures = reports.filter((r) => !r.ok && !r.task.startsWith("app:"));
    if (failedApps.length) setStuck((apps ?? []).filter((a) => failedApps.includes(a.id)));
    if (otherFailures.length) setResults({ title, reports });
    else if (!failedApps.length) toast.push("success", title, reports.length ? `${reports.length} acciones completadas` : "No había nada que cambiar");
    await Promise.all([refreshCurrent(), refreshApps()]);
  };

  const apply = async () => {
    const p = preview;
    if (!p) return;
    setPreview(null);
    setBusy(true);
    try {
      await finish(`${p.profile.name} activado`, await api.modes.apply(p.profile.id));
    } catch (err) {
      notifyError(toast, err, "No se pudo activar el modo");
    } finally {
      setBusy(false);
    }
  };

  const restore = async () => {
    setBusy(true);
    try {
      await finish("Modo desactivado", await api.modes.restore());
    } catch (err) {
      notifyError(toast, err, "No se pudo salir del modo");
    } finally {
      setBusy(false);
    }
  };

  const forceClose = async () => {
    const ids = stuck.map((a) => a.id);
    setStuck([]);
    try {
      await api.modes.forceClose(ids);
      toast.push("success", "Cierre forzado", ids.length === 1 ? "1 app cerrada" : `${ids.length} apps cerradas`);
    } catch (err) {
      toast.push("error", "No se pudo forzar el cierre", errorMessage(err));
    }
    await refreshApps();
  };

  const toggleAlwaysOn = async (app: AppStatus, enabled: boolean) => {
    setApps((list) => list?.map((a) => (a.id === app.id ? { ...a, alwaysOn: enabled } : a)));
    try {
      await api.modes.setAlwaysOn(app.id, enabled);
    } catch (err) {
      toast.push("error", "No se pudo guardar", errorMessage(err));
      await refreshApps();
    }
  };

  const installed = (apps ?? []).filter((a) => a.installed);

  return (
    <section className="view">
      <PageHeader title="Modos" subtitle="Prepara el equipo para jugar o programar con un clic, y vuelve atrás cuando quieras">
        <button className="btn" onClick={() => void refreshApps()} disabled={appsLoading}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>

      {current && (
        <div className="card inline-card">
          <Layers size={18} />
          <div>
            <strong>{current.profileName} activo</strong>
            <span className="muted small">
              Desde {formatDateTime(current.appliedAt * 1000)}. Al salir se {describeRestore(current.closedApps.length, current.stoppedServices.length + current.startedServices.length)}.
            </span>
          </div>
          <button className="btn btn-primary btn-small" disabled={busy} onClick={() => void restore()}>
            {busy ? <Loader2 size={14} className="spin" /> : <Undo2 size={14} />} Salir del modo
          </button>
        </div>
      )}

      <ErrorBanner error={profilesError ?? appsError} />

      <div className="service-grid">
        {(profiles ?? []).map((p) => (
          <ModeCard key={p.id} profile={p} active={current?.profileId === p.id} loading={loadingPreview === p.id} disabled={busy || loadingPreview !== null} onActivate={() => void openPreview(p.id)} />
        ))}
      </div>

      <h2 className="section-title">Aplicaciones</h2>
      <p className="muted small">
        Las marcadas como <strong>siempre activas</strong> no se cierran en ningún modo. Para añadir apps al catálogo, crea <span className="mono">~/.config/admin-tasks/apps.toml</span>.
      </p>
      {appsLoading && !apps ? (
        <Loading label="Buscando aplicaciones…" />
      ) : installed.length === 0 ? (
        <EmptyState icon={<Search size={28} />} title="Ninguna app del catálogo instalada" />
      ) : (
        (["game", "dev", "general"] as AppCategory[]).map((cat) => {
          const list = installed.filter((a) => a.category === cat);
          if (!list.length) return null;
          return (
            <div key={cat} className="card">
              <h3>{CATEGORY_LABEL[cat]}</h3>
              <ul className="version-list">
                {list.map((a) => (
                  <li key={a.id}>
                    <div className="version-main">
                      <strong>{a.name}</strong>
                      {a.running ? <span className="pill pill-ok">En marcha</span> : <span className="pill pill-muted">Cerrada</span>}
                    </div>
                    <div className="version-actions">
                      <Switch checked={a.alwaysOn} onChange={(v) => void toggleAlwaysOn(a, v)} label="Siempre activa" />
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          );
        })
      )}

      <PreviewDialog preview={preview} onConfirm={() => void apply()} onCancel={() => setPreview(null)} />

      <ConfirmDialog open={stuck.length > 0} title="Algunas apps no se cerraron" confirmLabel="Forzar cierre" danger onConfirm={() => void forceClose()} onCancel={() => setStuck([])}>
        <p>Estas apps siguen abiertas. Puede que tengan cambios sin guardar o un diálogo esperando tu respuesta:</p>
        <ul>
          {stuck.map((a) => (
            <li key={a.id}>
              <strong>{a.name}</strong>
            </li>
          ))}
        </ul>
        <p className="muted small">Lo recomendable es cerrarlas tú (guardando el trabajo). «Forzar cierre» las termina al instante y se pierde lo que no esté guardado.</p>
      </ConfirmDialog>

      <Modal open={results !== null} title={results?.title ?? ""} onClose={() => setResults(null)}>
        <ul className="tool-notes">
          {results?.reports.map((r, i) => (
            <li key={i} className={r.ok ? undefined : "warn-text"}>
              {r.ok ? "✓" : "✗"} {r.message}
            </li>
          ))}
        </ul>
      </Modal>
    </section>
  );
}

function describeRestore(apps: number, services: number): string {
  const parts = [];
  if (apps) parts.push(apps === 1 ? "reabrirá 1 app" : `reabrirán ${apps} apps`);
  if (services) parts.push(services === 1 ? "restaurará 1 servicio" : `restaurarán ${services} servicios`);
  parts.push("restaurarán energía y avisos");
  return parts.join(", ");
}

function ModeCard({ profile: p, active, loading, disabled, onActivate }: { profile: Profile; active: boolean; loading: boolean; disabled: boolean; onActivate: () => void }) {
  const Icon = ICONS[p.icon ?? ""] ?? Layers;
  const chips: string[] = [];
  if (p.stopAppCategories.length) chips.push(`Cierra: ${p.stopAppCategories.map((c) => CATEGORY_LABEL[c].toLowerCase()).join(", ")}`);
  if (p.stopServices.length || p.stopAllCompose) chips.push("Apaga servicios");
  if (p.startServices.length) chips.push("Arranca servicios");
  if (p.powerProfile) chips.push(`Energía: ${POWER_LABEL[p.powerProfile] ?? p.powerProfile}`);
  if (p.doNotDisturb) chips.push("No molestar");
  if (p.pauseIndexing) chips.push("Pausa la indexación");

  return (
    <article className={`service-card ${active ? "is-running" : ""}`}>
      <header>
        <div>
          <h3>
            <Icon size={16} /> {p.name}
          </h3>
        </div>
        {active && <span className="pill pill-ok">Activo</span>}
      </header>
      <p className="service-desc">{p.description}</p>
      <div className="service-meta">
        {chips.map((c) => (
          <span key={c} className="tag">
            {c}
          </span>
        ))}
      </div>
      <div className="btn-group">
        <button className="btn btn-primary btn-small" disabled={disabled} onClick={onActivate}>
          {loading ? <Loader2 size={14} className="spin" /> : <Power size={14} />} {active ? "Volver a aplicar" : "Activar"}
        </button>
      </div>
    </article>
  );
}

function PreviewDialog({ preview: p, onConfirm, onCancel }: { preview: ModePreview | null; onConfirm: () => void; onCancel: () => void }) {
  const nothing = p && !p.closeApps.length && !p.stopServices.length && !p.startServices.length && !p.powerProfile && p.doNotDisturb === null && !p.pauseIndexing;
  return (
    <ConfirmDialog open={p !== null} title={p ? `Activar ${p.profile.name}` : ""} confirmLabel="Activar" onConfirm={onConfirm} onCancel={onCancel}>
      {p && (
        <>
          {p.closeApps.length > 0 && (
            <>
              <p>
                <strong>Se cerrarán estas apps</strong> (guarda tu trabajo antes):
              </p>
              <ul>
                {p.closeApps.map((a) => (
                  <li key={a.id}>{a.name}</li>
                ))}
              </ul>
            </>
          )}
          {p.keptApps.length > 0 && (
            <p className="muted small">
              <RotateCcw size={12} /> Se mantienen abiertas por ser «siempre activas»: {p.keptApps.map((a) => a.name).join(", ")}.
            </p>
          )}
          {p.stopServices.length > 0 && (
            <p>
              <ServerCog size={13} /> Se detendrán: {p.stopServices.join(", ")}.
            </p>
          )}
          {p.startServices.length > 0 && (
            <p>
              <ServerCog size={13} /> Se iniciarán: {p.startServices.join(", ")}.
            </p>
          )}
          {p.powerProfile && (
            <p>
              <Zap size={13} /> Energía: {POWER_LABEL[p.powerProfile] ?? p.powerProfile}.
            </p>
          )}
          {p.doNotDisturb !== null && (
            <p>
              <BellOff size={13} /> {p.doNotDisturb ? "Se activará «No molestar»." : "Se desactivará «No molestar»."}
            </p>
          )}
          {p.pauseIndexing && <p>La indexación de archivos se pausará.</p>}
          {nothing && <p className="muted">No hay nada que cambiar ahora mismo: el equipo ya está así.</p>}
          <p className="muted small">«Salir del modo» deshace estos cambios y reabre las apps cerradas.</p>
        </>
      )}
    </ConfirmDialog>
  );
}
