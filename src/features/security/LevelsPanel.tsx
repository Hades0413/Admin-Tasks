import { CheckCircle2, Loader2, ShieldCheck, XCircle } from "lucide-react";
import { useEffect, useState } from "react";

import { api, PROGRESS_EVENT, type TaskReport } from "../../api";
import { Loading } from "../../components/Common";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { useEvent } from "../../hooks/useEvent";
import { usePolling } from "../../hooks/usePolling";

/** Niveles de seguridad: elige un nivel, revisa sus medidas y aplícalas de una vez. */
export function LevelsPanel({ onApplied }: { onApplied: () => void }) {
  const toast = useToast();
  const { data: levels } = usePolling(api.levels.list, null);
  const [level, setLevel] = useState("recommended");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<TaskReport[]>([]);

  const current = levels?.find((l) => l.id === level);
  useEffect(() => {
    if (current) setSelected(new Set(current.items.map((i) => i.fix)));
  }, [current]);

  useEvent<TaskReport>(PROGRESS_EVENT, (r) => setProgress((p) => [...p, r]), running);

  if (!levels) return <Loading />;

  const apply = async () => {
    setRunning(true);
    setProgress([]);
    try {
      const reports = await api.levels.apply(level, [...selected]);
      const failed = reports.filter((r) => !r.ok).length;
      toast.push(failed ? "error" : "success", `Nivel «${current?.name}» aplicado`, failed ? `${failed} medidas fallaron` : `${reports.length} medidas aplicadas`);
      onApplied();
    } catch (err) {
      notifyError(toast, err, "Error");
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="levels">
      <div className="level-picker">
        {levels.map((l) => (
          <button key={l.id} className={`level-btn ${level === l.id ? "is-active" : ""}`} onClick={() => setLevel(l.id)} disabled={running}>
            <ShieldCheck size={20} />
            <strong>{l.name}</strong>
            <span className="muted small">{l.description}</span>
            <span className="small">{l.items.length} medidas</span>
          </button>
        ))}
      </div>

      <div className="cleanup-list">
        {current?.items.map((i) => (
          <label key={i.fix} className={`cleanup-item ${selected.has(i.fix) ? "is-checked" : ""}`}>
            <input
              type="checkbox"
              disabled={running}
              checked={selected.has(i.fix)}
              onChange={() =>
                setSelected((s) => {
                  const n = new Set(s);
                  if (n.has(i.fix)) n.delete(i.fix);
                  else n.add(i.fix);
                  return n;
                })
              }
            />
            <div className="cleanup-text">
              <strong>{i.title}</strong>
              <span className="muted small">{i.description}</span>
              {i.impact && <span className="warn-text small">Ten en cuenta: {i.impact}</span>}
            </div>
            <span className={`risk-tag ${i.needsPassword ? "risk-moderate" : "risk-safe"}`}>{i.needsPassword ? "Pide contraseña" : "Sin contraseña"}</span>
            <span />
          </label>
        ))}
      </div>

      <div className="toolbar">
        <span className="muted small">Las medidas se pueden revertir desde Servicios, Usuarios o Ajustes. Revisa los avisos «Ten en cuenta».</span>
        <button className="btn btn-primary" disabled={running || selected.size === 0} onClick={() => void apply()}>
          {running ? <Loader2 size={15} className="spin" /> : <ShieldCheck size={15} />} Aplicar nivel «{current?.name}»
        </button>
      </div>

      {(running || progress.length > 0) && (
        <div className="progress-log">
          {progress.length === 0 && <span className="muted">Aplicando… autoriza en el diálogo de contraseña cuando aparezca.</span>}
          {progress.map((r, i) => (
            <div key={i} className={r.ok ? "" : "warn-text"}>
              {r.ok ? <CheckCircle2 size={14} className="ok-icon" /> : <XCircle size={14} />} {r.message}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
