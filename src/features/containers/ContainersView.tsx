import { AlertTriangle, Box, FileText, Loader2, Play, RotateCw, Square } from "lucide-react";
import { useDeferredValue, useMemo, useState } from "react";

import { api, errorMessage, type ContainerAction, type ContainerInfo, type PortMapping } from "../../api";
import { EmptyState, ErrorBanner, Loading, PageHeader, SearchInput } from "../../components/Common";
import { LogViewer } from "../../components/LogViewer";
import { StatusPill } from "../../components/StatusPill";
import { Switch } from "../../components/Switch";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const REFRESH_MS = 4000;
const NO_PROJECT = "Sin proyecto compose";

/** "restarting" cuenta como en marcha: hay que poder detener un contenedor en bucle de reinicio. */
const isUp = (c: ContainerInfo) => c.state === "running" || c.state === "restarting";

const isExposed = (p: PortMapping) => p.hostPort !== null && (!p.hostIp || p.hostIp === "0.0.0.0" || p.hostIp === "::");

function portLabel(p: PortMapping): string {
  if (p.hostPort === null) return `${p.containerPort}/${p.protocol}`;
  const host = !p.hostIp || p.hostIp === "0.0.0.0" || p.hostIp === "::" ? "0.0.0.0" : p.hostIp;
  return `${host}:${p.hostPort}→${p.containerPort}`;
}

/** Une los mapeos IPv4/IPv6 del mismo puerto para no duplicarlos. */
function uniquePorts(ports: PortMapping[]): PortMapping[] {
  const seen = new Set<string>();
  return ports.filter((p) => {
    const key = `${isExposed(p) ? "*" : p.hostIp}:${p.hostPort}:${p.containerPort}:${p.protocol}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function ContainersView({ active, onOpenDevServices }: { active: boolean; onOpenDevServices: () => void }) {
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.containers.list, REFRESH_MS, active);
  const [busy, setBusy] = useState<Record<string, ContainerAction>>({});
  const [query, setQuery] = useState("");
  const [onlyRunning, setOnlyRunning] = useState(false);
  const deferredQuery = useDeferredValue(query.trim().toLowerCase());
  const [logsFor, setLogsFor] = useState<ContainerInfo | null>(null);

  const groups = useMemo(() => {
    const map = new Map<string, ContainerInfo[]>();
    for (const c of data ?? []) {
      if (onlyRunning && !isUp(c)) continue;
      if (deferredQuery && !`${c.name} ${c.image}`.toLowerCase().includes(deferredQuery)) continue;
      const key = c.composeProject ?? NO_PROJECT;
      map.set(key, [...(map.get(key) ?? []), c]);
    }
    return [...map.entries()];
  }, [data, onlyRunning, deferredQuery]);

  const run = async (c: ContainerInfo, action: ContainerAction) => {
    setBusy((b) => ({ ...b, [c.id]: action }));
    try {
      await api.containers.action(c.id, action);
      toast.push("success", `${c.name}: ${action === "start" ? "iniciado" : action === "stop" ? "detenido" : "reiniciado"}`);
    } catch (err) {
      toast.push("error", `No se pudo actuar sobre ${c.name}`, errorMessage(err));
    } finally {
      setBusy(({ [c.id]: _, ...rest }) => rest);
      void refresh();
    }
  };

  const runGroup = async (items: ContainerInfo[], action: ContainerAction) => {
    const targets = items.filter((c) => (action === "stop" ? isUp(c) : !isUp(c)));
    await Promise.all(targets.map((c) => run(c, action)));
  };

  const running = (data ?? []).filter((c) => c.state === "running").length;
  const dockerDown = !!error && !data;

  return (
    <section className="view">
      <PageHeader title="Contenedores" subtitle={`Arranca, para y revisa tus contenedores de Docker${data ? ` (${running} de ${data.length} en marcha)` : ""}`}>
        <SearchInput value={query} onChange={setQuery} placeholder="Buscar contenedor o imagen" />
        <Switch checked={onlyRunning} onChange={setOnlyRunning} label="Solo en ejecución" />
      </PageHeader>

      {dockerDown ? (
        <EmptyState icon={<Box size={32} />} title="Docker no responde">
          <p>{errorMessage(error)}</p>
          <button className="btn btn-primary" onClick={onOpenDevServices}>
            Ir a Servicios de desarrollo para iniciarlo
          </button>
        </EmptyState>
      ) : (
        <>
          <ErrorBanner error={error} />
          {loading && !data && <Loading />}
          {data && data.length === 0 && <EmptyState icon={<Box size={32} />} title="No hay contenedores">
              <p>Cuando crees uno con Docker o Docker Compose aparecerá aquí.</p>
            </EmptyState>}
          {groups.map(([project, items]) => (
            <div key={project} className="service-group">
              <div className="group-header">
                <h2>{project}</h2>
                <span className="muted small">
                  {items.filter((c) => c.state === "running").length}/{items.length} en ejecución
                </span>
                <div className="btn-group">
                  <button className="btn btn-small" onClick={() => void runGroup(items, "start")}>
                    <Play size={13} /> Iniciar todos
                  </button>
                  <button className="btn btn-small" onClick={() => void runGroup(items, "stop")}>
                    <Square size={13} /> Detener todos
                  </button>
                </div>
              </div>
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>Nombre</th>
                      <th>Imagen</th>
                      <th>Estado</th>
                      <th>Puertos</th>
                      <th className="num">Acciones</th>
                    </tr>
                  </thead>
                  <tbody>
                    {items.map((c) => {
                      const isBusy = busy[c.id] !== undefined;
                      const isRunning = isUp(c);
                      return (
                        <tr key={c.id}>
                          <td className="nowrap">
                            <strong>{c.name}</strong>
                          </td>
                          <td className="mono small ellipsis" title={c.image}>
                            {c.image}
                          </td>
                          <td>
                            <StatusPill state={c.state} label={c.status} />
                          </td>
                          <td>
                            <div className="ports">
                              {uniquePorts(c.ports).map((p) => (
                                <span
                                  key={portLabel(p)}
                                  className={`port ${isExposed(p) ? "port-exposed" : ""}`}
                                  title={isExposed(p) ? "Accesible desde la red: Docker se salta UFW" : undefined}
                                >
                                  {isExposed(p) && <AlertTriangle size={11} />}
                                  {portLabel(p)}
                                </span>
                              ))}
                            </div>
                          </td>
                          <td className="num">
                            <div className="btn-group end">
                              <button className="icon-btn" onClick={() => setLogsFor(c)} title="Ver logs">
                                <FileText size={15} />
                              </button>
                              {isBusy ? (
                                <Loader2 size={16} className="spin" />
                              ) : isRunning ? (
                                <>
                                  <button className="icon-btn" onClick={() => void run(c, "restart")} title="Reiniciar">
                                    <RotateCw size={15} />
                                  </button>
                                  <button className="icon-btn" onClick={() => void run(c, "stop")} title="Detener">
                                    <Square size={15} />
                                  </button>
                                </>
                              ) : (
                                <button className="icon-btn" onClick={() => void run(c, "start")} title="Iniciar">
                                  <Play size={15} />
                                </button>
                              )}
                            </div>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </div>
          ))}
        </>
      )}
      {logsFor && <LogViewer title={logsFor.name} fetch={(n) => api.containers.logs(logsFor.id, n)} onClose={() => setLogsFor(null)} />}
    </section>
  );
}
