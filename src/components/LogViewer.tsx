import { Copy, Pause, Play, RefreshCw } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";

import { errorMessage } from "../api";
import { SearchInput } from "./Common";
import { Modal } from "./Modal";
import { useToast } from "./Toast";

interface Props {
  title: string;
  /** Devuelve las últimas `lines` líneas. */
  fetch: (lines: number) => Promise<string[]>;
  onClose: () => void;
}

const LEVEL = /\b(error|err|fatal|panic|failed|exception|critical|crit)\b/i;
const WARN = /\b(warn|warning|deprecated)\b/i;
const REFRESH_MS = 2000;

export function LogViewer({ title, fetch, onClose }: Props) {
  const toast = useToast();
  const [lines, setLines] = useState<string[]>([]);
  const [count, setCount] = useState(300);
  const [follow, setFollow] = useState(true);
  const [query, setQuery] = useState("");
  const [onlyErrors, setOnlyErrors] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(true);
  const boxRef = useRef<HTMLPreElement>(null);
  const fetchRef = useRef(fetch);
  fetchRef.current = fetch;

  const load = async () => {
    try {
      setLines(await fetchRef.current(count));
      setError(null);
    } catch (err) {
      setError(err);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
    if (!follow) return;
    const id = window.setInterval(() => void load(), REFRESH_MS);
    return () => window.clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [count, follow]);

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return lines.filter((l) => (!onlyErrors || LEVEL.test(l)) && (!q || l.toLowerCase().includes(q)));
  }, [lines, query, onlyErrors]);

  // Con "seguir" activo se mantiene el scroll al final.
  useEffect(() => {
    if (follow && boxRef.current) boxRef.current.scrollTop = boxRef.current.scrollHeight;
  }, [visible, follow]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(visible.join("\n"));
      toast.push("success", `${visible.length} líneas copiadas`);
    } catch (err) {
      toast.push("error", "No se pudo copiar", errorMessage(err));
    }
  };

  return (
    <Modal open title={`Logs · ${title}`} onClose={onClose} size="lg">
      <div className="log-toolbar">
        <SearchInput value={query} onChange={setQuery} placeholder="Filtrar líneas" />
        <label className="check">
          <input type="checkbox" checked={onlyErrors} onChange={(e) => setOnlyErrors(e.target.checked)} /> Solo errores
        </label>
        <select className="select" value={count} onChange={(e) => setCount(Number(e.target.value))} aria-label="Líneas">
          {[100, 300, 1000, 2000].map((n) => (
            <option key={n} value={n}>
              Últimas {n}
            </option>
          ))}
        </select>
        <button className="btn btn-small" onClick={() => setFollow(!follow)} title={follow ? "Pausar" : "Seguir en vivo"}>
          {follow ? <Pause size={13} /> : <Play size={13} />} {follow ? "En vivo" : "Pausado"}
        </button>
        <button className="icon-btn" onClick={() => void load()} title="Recargar">
          <RefreshCw size={15} />
        </button>
        <button className="icon-btn" onClick={() => void copy()} title="Copiar">
          <Copy size={15} />
        </button>
      </div>
      {error ? <p className="warn-text">{errorMessage(error)}</p> : null}
      <pre ref={boxRef} className="log-box">
        {loading ? "Cargando…" : visible.length === 0 ? "Sin líneas." : null}
        {visible.map((l, i) => (
          <div key={i} className={LEVEL.test(l) ? "log-err" : WARN.test(l) ? "log-warn" : undefined}>
            {l}
          </div>
        ))}
      </pre>
      <p className="muted small">
        {visible.length} de {lines.length} líneas{follow ? " · se actualiza cada 2 s" : ""}
      </p>
    </Modal>
  );
}
