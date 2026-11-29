import { Skull, XCircle } from "lucide-react";
import { memo, useCallback, useDeferredValue, useMemo, useState } from "react";

import { api, errorMessage, type KillMode, type ProcessInfo } from "../../api";
import { ErrorBanner, Loading, PageHeader, SearchInput } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Switch } from "../../components/Switch";
import { useToast } from "../../components/Toast";
import { useLatestSample } from "../../hooks/usePerformance";
import { usePolling } from "../../hooks/usePolling";
import { useWindowedRows } from "../../hooks/useWindowedRows";
import { SpacerRow } from "../../components/SpacerRow";
import { useSort } from "../../hooks/useSort";
import { formatBytes, formatPercent, formatRate } from "../../lib/format";

type Column = "name" | "pid" | "user" | "status" | "cpu" | "memory" | "disk" | "threads";

const ACCESSORS: Record<Column, (p: ProcessInfo) => string | number> = {
  name: (p) => p.name.toLowerCase(),
  pid: (p) => p.pid,
  user: (p) => p.user,
  status: (p) => p.status,
  cpu: (p) => p.cpu,
  memory: (p) => p.memory,
  disk: (p) => p.diskReadBps + p.diskWriteBps,
  threads: (p) => p.threads,
};

const COLUMNS: { key: Column; label: string; numeric?: boolean }[] = [
  { key: "name", label: "Nombre" },
  { key: "pid", label: "PID", numeric: true },
  { key: "user", label: "Usuario" },
  { key: "status", label: "Estado" },
  { key: "cpu", label: "CPU", numeric: true },
  { key: "memory", label: "Memoria", numeric: true },
  { key: "disk", label: "Disco", numeric: true },
  { key: "threads", label: "Hilos", numeric: true },
];

const REFRESH_MS = 2000;
const MAX_ROWS = 400;

/** Intensidad del fondo de la celda (estilo "mapa de calor" del Administrador de Windows). */
function heat(ratio: number): React.CSSProperties | undefined {
  if (ratio < 0.02) return undefined;
  return { background: `color-mix(in srgb, var(--heat) ${Math.min(80, Math.round(ratio * 100))}%, transparent)` };
}

export function ProcessesView({ active }: { active: boolean }) {
  // Uso global (del muestreador), igual que la cabecera del Administrador de Windows.
  const last = useLatestSample(active);
  const totalMemory = last?.memTotal ?? 0;
  const cpuTotal = last?.cpuTotal ?? 0;
  const memUsedPct = last?.memTotal ? (last.memUsed / last.memTotal) * 100 : 0;
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.processes.list, REFRESH_MS, active);
  const [query, setQuery] = useState("");
  const [onlyMine, setOnlyMine] = useState(false);
  const [selected, setSelected] = useState<number | null>(null);
  const [pending, setPending] = useState<{ proc: ProcessInfo; mode: KillMode } | null>(null);
  const deferredQuery = useDeferredValue(query.trim().toLowerCase());

  const filtered = useMemo(() => {
    const rows = data ?? [];
    return rows.filter(
      (p) =>
        (!onlyMine || p.owned) &&
        (!deferredQuery ||
          p.name.toLowerCase().includes(deferredQuery) ||
          String(p.pid) === deferredQuery ||
          p.command.toLowerCase().includes(deferredQuery)),
    );
  }, [data, onlyMine, deferredQuery]);

  const { sorted, sort, toggle } = useSort<ProcessInfo, Column>(filtered, { key: "cpu", dir: "desc" }, ACCESSORS);
  const visible = useMemo(() => sorted.slice(0, MAX_ROWS), [sorted]);
  const select = useCallback((pid: number) => setSelected((cur) => (cur === pid ? null : pid)), []);
  const askKill = useCallback((proc: ProcessInfo) => setPending({ proc, mode: "terminate" }), []);
  const selectedProc = data?.find((p) => p.pid === selected) ?? null;

  const totals = useMemo(() => {
    const rows = data ?? [];
    return {
      disk: rows.reduce((acc, p) => acc + p.diskReadBps + p.diskWriteBps, 0),
    };
  }, [data]);

  const confirmKill = async () => {
    if (!pending) return;
    const { proc, mode } = pending;
    setPending(null);
    try {
      await api.processes.kill(proc.pid, mode);
      toast.push("success", mode === "kill" ? "Proceso forzado a cerrar" : "Señal de cierre enviada", `${proc.name} (PID ${proc.pid})`);
      setSelected(null);
      window.setTimeout(() => void refresh(), 400);
    } catch (err) {
      toast.push("error", "No se pudo finalizar el proceso", errorMessage(err));
    }
  };

  return (
    <section className="view">
      <PageHeader title="Procesos" subtitle={`Programas en marcha y lo que consumen${data ? ` (${data.length} procesos)` : ""}`}>
        <SearchInput value={query} onChange={setQuery} placeholder="Buscar por nombre, PID o comando" />
        <Switch checked={onlyMine} onChange={setOnlyMine} label="Solo míos" />
        <button
          className="btn"
          disabled={!selectedProc}
          onClick={() => selectedProc && setPending({ proc: selectedProc, mode: "terminate" })}
          title="Envía SIGTERM: el proceso puede cerrarse de forma ordenada"
        >
          <XCircle size={16} /> Finalizar tarea
        </button>
        <button
          className="btn btn-danger-ghost"
          disabled={!selectedProc}
          onClick={() => selectedProc && setPending({ proc: selectedProc, mode: "kill" })}
          title="Envía SIGKILL: cierre inmediato, sin guardar"
        >
          <Skull size={16} /> Forzar
        </button>
      </PageHeader>

      <ErrorBanner error={error} />
      {loading && !data ? (
        <Loading />
      ) : (
        <div className="table-wrap">
          <table className="table table-processes">
            <thead>
              <tr>
                {COLUMNS.map((c) => (
                  <th
                    key={c.key}
                    className={c.numeric ? "num" : undefined}
                    aria-sort={sort.key === c.key ? (sort.dir === "asc" ? "ascending" : "descending") : "none"}
                  >
                    <button className="th-btn" onClick={() => toggle(c.key)}>
                      {c.key === "cpu" && <span className="th-total">{formatPercent(cpuTotal)}</span>}
                      {c.key === "memory" && <span className="th-total">{formatPercent(memUsedPct)}</span>}
                      {c.key === "disk" && <span className="th-total">{formatRate(totals.disk)}</span>}
                      <span>
                        {c.label}
                        {sort.key === c.key ? (sort.dir === "asc" ? " ▲" : " ▼") : ""}
                      </span>
                    </button>
                  </th>
                ))}
              </tr>
            </thead>
            <ProcessRows rows={visible} active={active} selected={selected} totalMemory={totalMemory} onSelect={select} onKill={askKill} />
          </table>
          {sorted.length > MAX_ROWS && (
            <p className="table-foot muted">Mostrando {MAX_ROWS} de {sorted.length}. Usa el buscador para acotar.</p>
          )}
        </div>
      )}

      <ConfirmDialog
        open={pending !== null}
        title={pending?.mode === "kill" ? "¿Forzar el cierre?" : "¿Finalizar la tarea?"}
        confirmLabel={pending?.mode === "kill" ? "Forzar cierre" : "Finalizar"}
        danger
        onConfirm={() => void confirmKill()}
        onCancel={() => setPending(null)}
      >
        {pending && (
          <>
            <p>
              <strong>{pending.proc.name}</strong> (PID {pending.proc.pid}, usuario {pending.proc.user})
            </p>
            <p className="muted">
              {pending.mode === "kill"
                ? "SIGKILL cierra el proceso al instante: se perderán los datos sin guardar."
                : "SIGTERM pide al proceso que se cierre de forma ordenada."}
            </p>
            {!pending.proc.owned && (
              <p className="warn-text">Este proceso es de otro usuario: el sistema lo rechazará sin privilegios.</p>
            )}
          </>
        )}
      </ConfirmDialog>
    </section>
  );
}

interface RowsProps {
  rows: ProcessInfo[];
  active: boolean;
  selected: number | null;
  totalMemory: number;
  onSelect: (pid: number) => void;
  onKill: (proc: ProcessInfo) => void;
}

/** Filas memorizadas: solo se repintan cuando llegan datos nuevos o cambia la selección. */
const ProcessRows = memo(function ProcessRows({ rows, active, selected, totalMemory, onSelect, onKill }: RowsProps) {
  // Solo las filas a la vista (de hasta 400): menos trabajo en cada refresco.
  const w = useWindowedRows(rows.length, active);
  return (
    <tbody ref={w.ref}>
      {w.padTop > 0 && <SpacerRow height={w.padTop} />}
      {rows.slice(w.start, w.end).map((p) => (
        <tr
          data-row
          key={p.pid}
          className={p.pid === selected ? "is-selected" : undefined}
          onClick={() => onSelect(p.pid)}
          onDoubleClick={() => onKill(p)}
          title={p.command || p.exe || p.name}
        >
          <td className="cell-name">
            <span className="proc-name">{p.name}</span>
            {!p.owned && <span className="tag">{p.user === "root" ? "root" : "otro usuario"}</span>}
          </td>
          <td className="num mono">{p.pid}</td>
          <td>{p.user}</td>
          <td className="muted">{p.status}</td>
          <td className="num" style={heat(p.cpu / 50)}>
            {formatPercent(p.cpu, 1)}
          </td>
          <td className="num" style={heat(totalMemory ? p.memory / totalMemory / 0.25 : 0)}>
            {formatBytes(p.memory)}
          </td>
          <td className="num" style={heat((p.diskReadBps + p.diskWriteBps) / 50e6)}>
            {formatRate(p.diskReadBps + p.diskWriteBps)}
          </td>
          <td className="num">{p.threads}</td>
        </tr>
      ))}
      {w.padBottom > 0 && <SpacerRow height={w.padBottom} />}
    </tbody>
  );
});
