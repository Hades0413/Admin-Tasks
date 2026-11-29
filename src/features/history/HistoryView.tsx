import { CheckCircle2, History, Loader2, RefreshCw, Trash2, Undo2, XCircle } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, type ActionEntry } from "../../api";
import { EmptyState, ErrorBanner, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const when = (ms: number) =>
  new Date(ms).toLocaleString(undefined, { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });

/** Lo que Admin Tasks ha cambiado en el equipo, con deshacer cuando es seguro. */
export function HistoryView({ active }: { active: boolean }) {
  const toast = useToast();
  const { data: entries, error, loading, refresh } = usePolling(api.actions.list, null, active);
  const [busy, setBusy] = useState<number | null>(null);
  const [confirm, setConfirm] = useState<ActionEntry | null>(null);
  const [clearing, setClearing] = useState(false);

  const undo = async (e: ActionEntry) => {
    setConfirm(null);
    setBusy(e.id);
    try {
      const r = await api.actions.undo(e.id);
      toast.push(r.ok ? "success" : "error", r.ok ? `Deshecho: ${r.message}` : "No se pudo deshacer", r.ok ? undefined : r.message);
    } catch (err) {
      notifyError(toast, err, "No se pudo deshacer");
    } finally {
      setBusy(null);
      await refresh();
    }
  };

  const clear = async () => {
    setClearing(false);
    try {
      await api.actions.clear();
      await refresh();
    } catch (err) {
      toast.push("error", "No se pudo borrar el historial", errorMessage(err));
    }
  };

  return (
    <section className="view">
      <PageHeader title="Historial" subtitle="Todo lo que Admin Tasks ha cambiado en tu equipo, con la opción de deshacerlo">
        {entries && entries.length > 0 && (
          <button className="btn" onClick={() => setClearing(true)}>
            <Trash2 size={15} /> Borrar historial
          </button>
        )}
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} className={loading ? "spin" : undefined} /> Actualizar
        </button>
      </PageHeader>

      {error ? <ErrorBanner error={error} /> : null}
      {entries && entries.length === 0 && (
        <EmptyState icon={<History size={28} />} title="Aún no hay acciones">
          Aquí aparecerá cada instalación, disco montado al iniciar, servicio o app de inicio que cambies desde Admin Tasks.
        </EmptyState>
      )}

      {entries && entries.length > 0 && (
        <ul className="version-list history-list">
          {entries.map((e) => (
            <li key={e.id} className={e.undone ? "is-undone" : undefined}>
              <div className="version-main">
                {e.ok ? <CheckCircle2 size={15} className="ok-text" /> : <XCircle size={15} className="bad-text" />}
                <strong>{e.title}</strong>
                {e.undone && <span className="pill">deshecho</span>}
              </div>
              <div className="muted small">
                {when(e.id)} · <span className="mono">{e.action}</span>
              </div>
              <div className="version-actions">
                {e.undo && !e.undone && (
                  <button className="btn btn-small" disabled={busy !== null} onClick={() => setConfirm(e)}>
                    {busy === e.id ? <Loader2 size={13} className="spin" /> : <Undo2 size={13} />} Deshacer
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}

      <ConfirmDialog open={confirm !== null} title="¿Deshacer esta acción?" confirmLabel="Deshacer" onConfirm={() => confirm && void undo(confirm)} onCancel={() => setConfirm(null)}>
        <p>{confirm?.title}</p>
        <p className="muted small">
          Se ejecutará: <span className="mono">{confirm?.undo}</span>
        </p>
      </ConfirmDialog>
      <ConfirmDialog open={clearing} title="¿Borrar el historial?" confirmLabel="Borrar" danger onConfirm={() => void clear()} onCancel={() => setClearing(false)}>
        <p>Se borra solo la lista; no se deshace nada. Ya no podrás deshacer estas acciones desde aquí.</p>
      </ConfirmDialog>
    </section>
  );
}
