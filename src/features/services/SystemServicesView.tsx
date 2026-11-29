import { FileText, Loader2, Play, RotateCw, Square } from "lucide-react";
import { useDeferredValue, useEffect, useMemo, useState } from "react";

import { api, ApiError, errorMessage, type ServiceAction, type ServiceScope, type UnitStatus } from "../../api";
import { ErrorBanner, Loading, PageHeader, SearchInput } from "../../components/Common";
import { LogViewer } from "../../components/LogViewer";
import { StatusPill } from "../../components/StatusPill";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { useWindowedRows } from "../../hooks/useWindowedRows";
import { SpacerRow } from "../../components/SpacerRow";
import { useSort } from "../../hooks/useSort";

type StateFilter = "all" | "active" | "inactive" | "failed";
type Column = "name" | "description" | "state" | "startup";

const ACCESSORS: Record<Column, (u: UnitStatus) => string> = {
  name: (u) => u.name,
  description: (u) => u.description,
  state: (u) => u.activeState,
  startup: (u) => u.unitFileState ?? "",
};

const STARTUP_LABEL: Record<string, string> = {
  enabled: "Automático",
  "enabled-runtime": "Automático (temporal)",
  disabled: "Manual",
  static: "Estático",
  indirect: "Indirecto",
  generated: "Generado",
  masked: "Bloqueado (masked)",
  alias: "Alias",
  transient: "Transitorio",
};

const REFRESH_MS = 6000;
const isActive = (u: UnitStatus) => ["active", "activating", "reloading"].includes(u.activeState);

export function SystemServicesView({ active }: { active: boolean }) {
  const toast = useToast();
  const [scope, setScope] = useState<ServiceScope>("system");
  const { data, error, loading, mutate, refresh } = usePolling(() => api.systemServices.list(scope), REFRESH_MS, active);
  const [query, setQuery] = useState("");
  const [stateFilter, setStateFilter] = useState<StateFilter>("all");
  const [busy, setBusy] = useState<string | null>(null);
  const [logsFor, setLogsFor] = useState<UnitStatus | null>(null);
  const deferredQuery = useDeferredValue(query.trim().toLowerCase());

  // Al cambiar de bus se recargan los datos inmediatamente (el primer render ya lo hace usePolling).
  const [scopeChanged, setScopeChanged] = useState(false);
  useEffect(() => {
    if (scopeChanged) void refresh();
  }, [scope, scopeChanged, refresh]);

  const switchScope = (next: ServiceScope) => {
    if (next === scope) return;
    mutate(() => undefined);
    setScopeChanged(true);
    setScope(next);
  };

  const filtered = useMemo(
    () =>
      (data ?? []).filter((u) => {
        if (u.scope !== scope) return false;
        if (stateFilter === "active" && !isActive(u)) return false;
        if (stateFilter === "inactive" && (isActive(u) || u.activeState === "failed")) return false;
        if (stateFilter === "failed" && u.activeState !== "failed") return false;
        return !deferredQuery || u.name.toLowerCase().includes(deferredQuery) || u.description.toLowerCase().includes(deferredQuery);
      }),
    [data, scope, stateFilter, deferredQuery],
  );
  const { sorted, sort, toggle } = useSort<UnitStatus, Column>(filtered, { key: "name", dir: "asc" }, ACCESSORS);
  // Cientos de servicios: solo se pintan las filas a la vista.
  const rowsWindow = useWindowedRows(sorted.length, active);

  const counts = useMemo(() => {
    const rows = (data ?? []).filter((u) => u.scope === scope);
    return { total: rows.length, active: rows.filter(isActive).length, failed: rows.filter((u) => u.activeState === "failed").length };
  }, [data, scope]);

  const run = async (unit: UnitStatus, action: ServiceAction) => {
    setBusy(unit.name);
    try {
      const updated = await api.systemServices.action(unit.name, unit.scope, action);
      mutate((prev) => prev?.map((u) => (u.name === updated.name ? { ...updated, description: updated.description || u.description } : u)));
      toast.push("success", `${unit.name}: hecho`);
    } catch (err) {
      const rejected = err instanceof ApiError && err.kind === "authRejected";
      toast.push(rejected ? "info" : "error", rejected ? "Acción cancelada" : `Error en ${unit.name}`, rejected ? undefined : errorMessage(err));
    } finally {
      setBusy(null);
    }
  };

  const header = (key: Column, label: string) => (
    <th aria-sort={sort.key === key ? (sort.dir === "asc" ? "ascending" : "descending") : "none"}>
      <button className="th-btn" onClick={() => toggle(key)}>
        <span>
          {label}
          {sort.key === key ? (sort.dir === "asc" ? " ▲" : " ▼") : ""}
        </span>
      </button>
    </th>
  );

  return (
    <section className="view">
      <PageHeader
        title="Servicios del sistema"
        subtitle={`Arranca, para o decide qué se inicia al encender (${counts.active} activos de ${counts.total}${counts.failed ? `, ${counts.failed} con error` : ""})`}
      >
        <div className="segmented" role="tablist">
          <button className={scope === "system" ? "is-active" : ""} onClick={() => switchScope("system")}>
            Sistema
          </button>
          <button className={scope === "user" ? "is-active" : ""} onClick={() => switchScope("user")}>
            Usuario
          </button>
        </div>
        <SearchInput value={query} onChange={setQuery} placeholder="Filtrar servicios" />
        <select className="select" value={stateFilter} onChange={(e) => setStateFilter(e.target.value as StateFilter)} aria-label="Estado">
          <option value="all">Todos</option>
          <option value="active">En ejecución</option>
          <option value="inactive">Detenidos</option>
          <option value="failed">Con error</option>
        </select>
      </PageHeader>

      <ErrorBanner error={error} />
      {loading && !data ? (
        <Loading />
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                {header("name", "Nombre")}
                {header("description", "Descripción")}
                {header("state", "Estado")}
                {header("startup", "Inicio")}
                <th className="num">Acciones</th>
              </tr>
            </thead>
            <tbody ref={rowsWindow.ref}>
              {rowsWindow.padTop > 0 && <SpacerRow height={rowsWindow.padTop} />}
              {sorted.slice(rowsWindow.start, rowsWindow.end).map((u) => {
                const running = isActive(u);
                const togglable = u.unitFileState === "enabled" || u.unitFileState === "disabled";
                return (
                  <tr data-row key={u.name}>
                    <td className="mono small">{u.name}</td>
                    <td className="ellipsis" title={u.description}>
                      {u.description || <span className="muted">—</span>}
                    </td>
                    <td>
                      <StatusPill state={u.activeState} />
                    </td>
                    <td>
                      {togglable ? (
                        <button
                          className="link-btn"
                          disabled={busy !== null}
                          onClick={() => void run(u, u.unitFileState === "enabled" ? "disable" : "enable")}
                          title={u.unitFileState === "enabled" ? "Pulsar para que no arranque con el sistema" : "Pulsar para que arranque con el sistema"}
                        >
                          {STARTUP_LABEL[u.unitFileState ?? ""]}
                        </button>
                      ) : (
                        <span className="muted">{STARTUP_LABEL[u.unitFileState ?? ""] ?? u.unitFileState ?? "—"}</span>
                      )}
                    </td>
                    <td className="num">
                      <div className="btn-group end">
                        <button className="icon-btn" onClick={() => setLogsFor(u)} title="Ver logs">
                          <FileText size={15} />
                        </button>
                        {busy === u.name ? (
                          <Loader2 size={16} className="spin" />
                        ) : (
                          <>
                            {running ? (
                              <button className="icon-btn" disabled={busy !== null} onClick={() => void run(u, "stop")} title="Detener">
                                <Square size={15} />
                              </button>
                            ) : (
                              <button
                                className="icon-btn"
                                disabled={busy !== null || u.unitFileState === "masked"}
                                onClick={() => void run(u, "start")}
                                title="Iniciar"
                              >
                                <Play size={15} />
                              </button>
                            )}
                            <button className="icon-btn" disabled={busy !== null || !running} onClick={() => void run(u, "restart")} title="Reiniciar">
                              <RotateCw size={15} />
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
              {rowsWindow.padBottom > 0 && <SpacerRow height={rowsWindow.padBottom} />}
            </tbody>
          </table>
        </div>
      )}
      {logsFor && <LogViewer title={logsFor.name} fetch={(n) => api.logs.service(logsFor.name, logsFor.scope, n)} onClose={() => setLogsFor(null)} />}
    </section>
  );
}
