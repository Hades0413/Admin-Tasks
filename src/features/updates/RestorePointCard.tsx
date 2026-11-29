import { ExternalLink, History, Loader2, Plus, RotateCcw, Trash2 } from "lucide-react";
import { useState } from "react";

import { api, type SnapshotList } from "../../api";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Switch } from "../../components/Switch";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

/** "2026-11-28_18-30-01" → "28/11/2026 18:30" */
function snapshotDate(name: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})_(\d{2})-(\d{2})/.exec(name);
  return m ? `${m[3]}/${m[2]}/${m[1]} ${m[4]}:${m[5]}` : name;
}

const TAGS: Record<string, string> = { O: "manual", B: "al arrancar", H: "cada hora", D: "diaria", W: "semanal", M: "mensual" };

/** Punto de restauración con Timeshift: estado, crear antes de actualizar, listar y borrar. */
export function RestorePointCard({ active }: { active: boolean }) {
  const toast = useToast();
  const { data: status, refresh } = usePolling(api.restore.status, null, active);
  const { data: settings, refresh: refreshSettings } = usePolling(api.settings.get, null, active);
  const [busy, setBusy] = useState<string | null>(null);
  const [list, setList] = useState<SnapshotList | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);

  const run = async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    try {
      await fn();
    } catch (err) {
      notifyError(toast, err, "Error");
    } finally {
      setBusy(null);
    }
  };

  const loadList = () => run("list", async () => setList(await api.restore.list()));

  const create = () =>
    run("create", async () => {
      const r = await api.restore.create();
      toast.push(r.ok ? "success" : "error", r.message);
      if (r.ok && list) setList(await api.restore.list());
    });

  const remove = (name: string) =>
    run("delete", async () => {
      setDeleting(null);
      const r = await api.restore.remove(name);
      toast.push(r.ok ? "success" : "error", r.message);
      setList(await api.restore.list());
    });

  const toggleBefore = (on: boolean) =>
    run("toggle", async () => {
      const s = await api.settings.get();
      await api.settings.save({ ...s, restore_point_before_update: on });
      await refreshSettings();
    });

  const install = () =>
    run("install", async () => {
      const r = await api.tools.install("timeshift");
      toast.push(r.ok ? "success" : "error", r.message);
      await refresh();
    });

  const open = () => run("open", async () => api.restore.open());

  return (
    <article className="tool-card restore-card">
      <header>
        <div>
          <h3>
            <History size={16} /> Punto de restauración
          </h3>
          <span className="muted small">
            {!status
              ? "Comprobando…"
              : !status.installed
                ? "Timeshift no está instalado"
                : !status.configured
                  ? "Timeshift instalado, falta configurarlo"
                  : `Timeshift (${status.mode.toUpperCase() || "configurado"})${status.schedules.length ? ` · automático: ${status.schedules.join(", ")}` : ""}`}
          </span>
        </div>
        {status?.configured && (
          <button className="btn btn-small btn-primary" disabled={busy !== null} onClick={() => void create()}>
            {busy === "create" ? <Loader2 size={13} className="spin" /> : <Plus size={13} />} Crear ahora
          </button>
        )}
      </header>

      {status && !status.installed && (
        <>
          <p className="muted small">Guarda una copia del sistema (no de tus archivos personales) para volver atrás si una actualización o instalación sale mal.</p>
          <div className="btn-group">
            <button className="btn btn-small btn-primary" disabled={busy !== null} onClick={() => void install()}>
              {busy === "install" ? <Loader2 size={13} className="spin" /> : <Plus size={13} />} Instalar Timeshift
            </button>
          </div>
        </>
      )}

      {status?.installed && !status.configured && (
        <>
          <p className="muted small">
            Ábrelo una vez y elige el <strong>tipo RSYNC</strong> y el <strong>disco donde guardar los puntos</strong> (mejor un disco distinto al del sistema). Admin Tasks no elige disco por ti.
          </p>
          <div className="btn-group">
            <button className="btn btn-small" disabled={busy !== null} onClick={() => void open()}>
              <ExternalLink size={13} /> Abrir Timeshift
            </button>
            <button className="btn btn-small" disabled={busy !== null} onClick={() => void refresh()}>
              Ya lo configuré
            </button>
          </div>
        </>
      )}

      {status?.configured && (
        <>
          <div>
            <Switch label="Crear un punto antes de actualizar el sistema" checked={settings?.restore_point_before_update ?? false} disabled={!settings || busy !== null} onChange={(v) => void toggleBefore(v)} />
          </div>
          <div className="btn-group">
            <button className="btn btn-small" disabled={busy !== null} onClick={() => void loadList()}>
              {busy === "list" ? <Loader2 size={13} className="spin" /> : <History size={13} />} {list ? "Actualizar lista" : "Ver puntos"}
            </button>
            <button className="btn btn-small" disabled={busy !== null} onClick={() => void open()} title="Restaurar se hace desde Timeshift, que reinicia el equipo de forma segura">
              <RotateCcw size={13} /> Restaurar…
            </button>
          </div>
          {list && (
            <>
              <p className="muted small">
                {list.snapshots.length} punto(s){list.device ? ` en ${list.device}` : ""}
                {list.free ? ` · ${list.free} libres` : ""}
              </p>
              <ul className="version-list">
                {list.snapshots.map((s) => (
                  <li key={s.name}>
                    <div className="version-main">
                      <strong>{snapshotDate(s.name)}</strong>
                      {s.tags.split("").map((t) => (
                        <span key={t} className="pill">
                          {TAGS[t] ?? t}
                        </span>
                      ))}
                    </div>
                    {s.description && <div className="muted small">{s.description}</div>}
                    <div className="version-actions">
                      <button className="btn btn-small btn-danger-ghost" disabled={busy !== null} onClick={() => setDeleting(s.name)} aria-label={`Borrar ${s.name}`}>
                        <Trash2 size={13} />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            </>
          )}
        </>
      )}

      <ConfirmDialog open={deleting !== null} title="¿Borrar este punto de restauración?" confirmLabel="Borrar" danger onConfirm={() => deleting && void remove(deleting)} onCancel={() => setDeleting(null)}>
        <p>{deleting ? snapshotDate(deleting) : ""}: ya no podrás volver a este estado.</p>
      </ConfirmDialog>
    </article>
  );
}
