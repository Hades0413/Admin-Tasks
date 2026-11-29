import { LifeBuoy, Loader2, Play, Square } from "lucide-react";
import { useEffect, useMemo, useState } from "react";

import { api, errorMessage, type Disk, type RescuePlan } from "../../api";
import { Meter } from "../../components/Common";
import { Modal } from "../../components/Modal";
import { useToast } from "../../components/Toast";
import { useJob } from "../../hooks/useJob";
import { formatBytes } from "../../lib/format";

/** Rescate de datos: copia todo lo legible de un disco a otro, sin escribir en el de origen. */
export function RescueModal({ disk, disks, onClose }: { disk: Disk | null; disks: Disk[]; onClose: () => void }) {
  const toast = useToast();
  const { job, follow } = useJob("rescue", disk !== null);
  const [source, setSource] = useState("");
  const [destination, setDestination] = useState("");
  const [plan, setPlan] = useState<RescuePlan | null>(null);
  const [busy, setBusy] = useState(false);

  // Origen: la partición montada del disco; destino: otro disco sano con más espacio.
  const defaults = useMemo(() => {
    if (!disk) return { source: "", destination: "" };
    const src = disk.partitions.find((p) => p.mountpoint && !p.system);
    const label = (src?.label ?? disk.name).replace(/[^A-Za-z0-9_-]/g, "_");
    const stamp = new Date().toISOString().slice(0, 10);
    const target = disks
      .filter((d) => d.path !== disk.path && d.ioErrors === 0)
      .flatMap((d) => d.partitions)
      .filter((p) => !p.system && p.mountpoint && p.available)
      .sort((a, b) => (b.available ?? 0) - (a.available ?? 0))[0];
    return { source: src?.mountpoint ?? "", destination: target?.mountpoint ? `${target.mountpoint}/Rescate-${label}-${stamp}` : "" };
  }, [disk, disks]);

  useEffect(() => {
    if (disk) {
      setSource(defaults.source);
      setDestination(defaults.destination);
      setPlan(null);
    }
  }, [disk, defaults]);

  const check = async () => {
    setBusy(true);
    try {
      setPlan(await api.rescue.plan(source, destination));
    } catch (err) {
      setPlan(null);
      toast.push("error", "No se puede rescatar así", errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const start = async () => {
    setBusy(true);
    try {
      await api.rescue.start(source, destination);
      follow();
    } catch (err) {
      toast.push("error", "No se pudo empezar", errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const running = job?.running ?? false;
  const finished = job && !job.running && job.ok !== null;

  return (
    <Modal open={disk !== null} title={<><LifeBuoy size={16} /> Rescatar datos de {disk?.model ?? disk?.name}</>} onClose={onClose} size="lg">
      <p className="muted small">
        Copia todo lo que se pueda leer a otro disco. Nunca escribe en el disco de origen, sigue aunque haya archivos dañados y al final deja un informe (<span className="mono">RESCATE-INFORME.txt</span>) con los que no se pudieron recuperar. Mientras dure, evita usar el disco que falla.
      </p>
      {!source && <p className="warn-text small">Monta primero la partición del disco (o identifícala en Discos si aparece como «no detectado»).</p>}
      <div className="form-stack">
        <label className="form-row">
          <span className="form-label">Copiar desde</span>
          <input className="input mono" value={source} disabled={running} onChange={(e) => { setSource(e.target.value); setPlan(null); }} />
        </label>
        <label className="form-row">
          <span className="form-label">A esta carpeta (en otro disco)</span>
          <input className="input mono" value={destination} disabled={running} placeholder="/media/tu-usuario/OtroDisco/Rescate" onChange={(e) => { setDestination(e.target.value); setPlan(null); }} />
        </label>
        {plan && (
          <p className="small">
            Se copiarán unos <strong>{formatBytes(plan.sourceUsed)}</strong>; en el destino hay <strong>{formatBytes(plan.destinationFree)}</strong> libres.
            {plan.warnings.map((w) => (
              <span key={w} className="warn-text">
                {" "}
                {w}
              </span>
            ))}
          </p>
        )}
        {running && job && (
          <>
            <Meter value={(job.progress ?? 0) * 100} />
            <p className="muted small">{job.message}</p>
          </>
        )}
        {finished && <p className={job.ok ? "ok-text small" : "warn-text small"}>{job.summary}</p>}
        {job && job.problems.length > 0 && (
          <details className="small" open={finished ?? false}>
            <summary>{job.problems.length} archivo(s) con errores de lectura</summary>
            <pre className="log-box small-box">{job.problems.join("\n")}</pre>
          </details>
        )}
        <div className="btn-group">
          {running ? (
            <button className="btn" onClick={() => void api.jobs.cancel("rescue")}>
              <Square size={14} /> Cancelar (se conserva lo copiado)
            </button>
          ) : plan ? (
            <button className="btn btn-primary" disabled={busy} onClick={() => void start()}>
              {busy ? <Loader2 size={14} className="spin" /> : <Play size={14} />} Empezar rescate
            </button>
          ) : (
            <button className="btn btn-primary" disabled={busy || !source || !destination} onClick={() => void check()}>
              {busy ? <Loader2 size={14} className="spin" /> : null} Comprobar
            </button>
          )}
        </div>
      </div>
    </Modal>
  );
}
