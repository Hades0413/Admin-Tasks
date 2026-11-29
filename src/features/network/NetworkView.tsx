import { Globe, PowerOff, ShieldCheck, ShieldAlert, Square, XCircle } from "lucide-react";
import { useDeferredValue, useMemo, useState } from "react";

import { api, errorMessage, type Connection, type ListeningSocket } from "../../api";
import { EmptyState, ErrorBanner, Loading, PageHeader, SearchInput } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Switch } from "../../components/Switch";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

type Tab = "ports" | "connections";

type PendingAction =
  | { kind: "kill"; socket: ListeningSocket }
  | { kind: "container"; socket: ListeningSocket; id: string }
  | { kind: "stop" | "disable"; socket: ListeningSocket };

export function NetworkView({ active }: { active: boolean }) {
  const [tab, setTab] = useState<Tab>("ports");
  return (
    <section className="view">
      <PageHeader title="Red" subtitle="Qué programas usan la red y qué puertos tienes abiertos">
        <div className="segmented" role="tablist">
          <button className={tab === "ports" ? "is-active" : ""} onClick={() => setTab("ports")}>
            Puertos en escucha
          </button>
          <button className={tab === "connections" ? "is-active" : ""} onClick={() => setTab("connections")}>
            Conexiones activas
          </button>
        </div>
      </PageHeader>
      {tab === "ports" ? <PortsPanel active={active} /> : <ConnectionsPanel active={active} />}
    </section>
  );
}

function PortsPanel({ active }: { active: boolean }) {
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.security.ports, 4000, active);
  const { data: containers } = usePolling(api.containers.list, 10000, active);
  const { data: firewall } = usePolling(api.security.firewall, null, active);
  const [query, setQuery] = useState("");
  const [onlyExposed, setOnlyExposed] = useState(false);
  const [pending, setPending] = useState<PendingAction | null>(null);
  const q = useDeferredValue(query.trim().toLowerCase());

  const rows = useMemo(
    () =>
      (data ?? []).filter(
        (s) =>
          (!onlyExposed || s.exposed) &&
          (!q || String(s.port).startsWith(q) || (s.process ?? "").toLowerCase().includes(q) || (s.container ?? "").toLowerCase().includes(q)),
      ),
    [data, onlyExposed, q],
  );

  const containerId = (name: string | null) => containers?.find((c) => c.name === name)?.id;

  const confirm = async () => {
    if (!pending) return;
    const p = pending;
    setPending(null);
    try {
      if (p.kind === "kill" && p.socket.pid) await api.processes.kill(p.socket.pid, "terminate");
      if (p.kind === "container") await api.containers.action(p.id, "stop");
      if ((p.kind === "stop" || p.kind === "disable") && p.socket.unit && p.socket.unitScope) {
        await api.systemServices.action(p.socket.unit, p.socket.unitScope, "stop");
        if (p.kind === "disable") await api.systemServices.action(p.socket.unit, p.socket.unitScope, "disable");
      }
      toast.push(
        "success",
        p.kind === "disable" ? `${p.socket.service ?? p.socket.unit} detenido y desactivado al iniciar` : `Puerto ${p.socket.port} liberado`,
        p.kind === "stop" || p.kind === "disable" ? "Puedes deshacerlo en Historial" : undefined,
      );
      window.setTimeout(() => void refresh(), 600);
    } catch (err) {
      toast.push("error", "No se pudo liberar el puerto", errorMessage(err));
    }
  };

  return (
    <>
      <div className="toolbar">
        <SearchInput value={query} onChange={setQuery} placeholder="¿Quién usa el puerto…? (p. ej. 3000)" />
        <Switch checked={onlyExposed} onChange={setOnlyExposed} label="Solo accesibles desde la red" />
      </div>
      <ErrorBanner error={error} />
      {firewall &&
        (firewall.active && firewall.blocksIncoming ? (
          <p className="banner small">
            <ShieldCheck size={14} /> El cortafuegos está activo y bloquea las conexiones entrantes: un puerto marcado «Red» solo es accesible desde fuera si una regla lo permite. Aun así, detén lo que no uses.
          </p>
        ) : (
          <p className="banner banner-warn small">
            <ShieldAlert size={14} /> {firewall.installed ? "El cortafuegos está desactivado" : "No hay cortafuegos (UFW)"}: cualquier puerto marcado «Red» es accesible desde tu red. Actívalo en Seguridad.
          </p>
        ))}
      {loading && !data ? (
        <Loading />
      ) : rows.length === 0 ? (
        <EmptyState icon={<Globe size={30} />} title={q ? `Nadie escucha en ${q}` : "No hay puertos abiertos"}>
          {q && <p>El puerto está libre.</p>}
        </EmptyState>
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Puerto</th>
                <th>Protocolo</th>
                <th>Dirección</th>
                <th>Alcance</th>
                <th>Proceso / contenedor</th>
                <th className="num">Liberar</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((s) => {
                const cid = containerId(s.container);
                return (
                  <tr key={`${s.protocol}-${s.address}-${s.port}`}>
                    <td className="mono">
                      <strong>{s.port}</strong>
                    </td>
                    <td className="mono small">{s.protocol}</td>
                    <td className="mono small">{s.address}</td>
                    <td>{s.exposed ? <span className="pill pill-bad">Red</span> : <span className="pill pill-muted">Solo local</span>}</td>
                    <td>
                      {s.container ? (
                        <>
                          <span className="tag">docker</span> {s.container}
                        </>
                      ) : s.process ? (
                        <>
                          {s.process} (PID {s.pid}){s.unit && <span className="tag">{s.unit}</span>}
                        </>
                      ) : s.unit ? (
                        <>
                          {s.service ?? s.unit} <span className="tag">servicio</span>
                        </>
                      ) : (
                        <span className="muted">root u otro usuario</span>
                      )}
                    </td>
                    <td className="num">
                      {cid ? (
                        <button className="icon-btn" title="Detener contenedor" aria-label="Detener contenedor" onClick={() => setPending({ kind: "container", socket: s, id: cid })}>
                          <Square size={15} />
                        </button>
                      ) : s.unit ? (
                        <span className="btn-group nowrap">
                          <button className="icon-btn" title="Detener el servicio (vuelve a arrancar al reiniciar)" aria-label="Detener el servicio (vuelve a arrancar al reiniciar)" onClick={() => setPending({ kind: "stop", socket: s })}>
                            <Square size={15} />
                          </button>
                          <button className="icon-btn" title="Detener y no arrancar al iniciar" aria-label="Detener y no arrancar al iniciar" onClick={() => setPending({ kind: "disable", socket: s })}>
                            <PowerOff size={15} />
                          </button>
                        </span>
                      ) : s.pid ? (
                        <button className="icon-btn" title="Finalizar proceso" aria-label="Finalizar proceso" onClick={() => setPending({ kind: "kill", socket: s })}>
                          <XCircle size={15} />
                        </button>
                      ) : (
                        <span className="muted small" title="Es un servicio del sistema: detenlo desde Servicios">
                          —
                        </span>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <ConfirmDialog
        open={pending !== null}
        title={`¿Liberar el puerto ${pending?.socket.port ?? ""}?`}
        confirmLabel={pending?.kind === "container" ? "Detener contenedor" : pending?.kind === "stop" ? "Detener servicio" : pending?.kind === "disable" ? "Detener y desactivar" : "Finalizar proceso"}
        danger
        onConfirm={() => void confirm()}
        onCancel={() => setPending(null)}
      >
        {pending?.kind === "container" ? (
          <p>
            Se detendrá el contenedor <strong>{pending.socket.container}</strong>.
          </p>
        ) : pending?.kind === "stop" || pending?.kind === "disable" ? (
          <>
            <p>
              Se detendrá <strong>{pending.socket.service ?? pending.socket.unit}</strong> (<span className="mono">{pending.socket.unit}</span>){pending.kind === "disable" ? " y ya no arrancará al encender el equipo" : "; volverá a arrancar al reiniciar"}.
            </p>
            <p className="muted small">Si es un servicio del sistema pedirá tu contraseña. Se puede deshacer desde Historial.</p>
          </>
        ) : (
          <p>
            Se enviará SIGTERM a <strong>{pending?.socket.process}</strong> (PID {pending?.socket.pid}).
          </p>
        )}
      </ConfirmDialog>
    </>
  );
}

function ConnectionsPanel({ active }: { active: boolean }) {
  const { data, error, loading } = usePolling(api.security.connections, 4000, active);
  const [query, setQuery] = useState("");
  const [hideLocal, setHideLocal] = useState(true);
  const q = useDeferredValue(query.trim().toLowerCase());

  const groups = useMemo(() => {
    const isLocal = (c: Connection) => c.remote.startsWith("127.") || c.remote === "::1" || c.remote.startsWith("::ffff:127.");
    const map = new Map<string, Connection[]>();
    for (const c of data ?? []) {
      if (hideLocal && isLocal(c)) continue;
      const owner = c.process ? `${c.process} (PID ${c.pid})` : "Procesos de root u otros usuarios";
      if (q && !`${owner} ${c.remote} ${c.remotePort} ${c.service ?? ""}`.toLowerCase().includes(q)) continue;
      map.set(owner, [...(map.get(owner) ?? []), c]);
    }
    return [...map.entries()].sort((a, b) => b[1].length - a[1].length);
  }, [data, hideLocal, q]);

  return (
    <>
      <div className="toolbar">
        <SearchInput value={query} onChange={setQuery} placeholder="Filtrar por proceso, IP o puerto" />
        <Switch checked={hideLocal} onChange={setHideLocal} label="Ocultar conexiones locales" />
      </div>
      <p className="hint">
        El ancho de banda por proceso requiere privilegios de root (eBPF); aquí se muestran las conexiones abiertas de cada proceso.
      </p>
      <ErrorBanner error={error} />
      {loading && !data && <Loading />}
      {groups.map(([owner, conns]) => (
        <details key={owner} className="conn-group" open={groups.length <= 6}>
          <summary>
            <strong>{owner}</strong> <span className="muted small">{conns.length} conexiones</span>
          </summary>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Remoto</th>
                  <th>Servicio</th>
                  <th>Local</th>
                  <th>Estado</th>
                  <th>Protocolo</th>
                </tr>
              </thead>
              <tbody>
                {conns.map((c, i) => (
                  <tr key={i}>
                    <td className="mono small">
                      {c.remote}:{c.remotePort}
                    </td>
                    <td>{c.service ?? <span className="muted">—</span>}</td>
                    <td className="mono small">
                      {c.local}:{c.localPort}
                    </td>
                    <td className="small">{c.state}</td>
                    <td className="mono small">{c.protocol}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </details>
      ))}
    </>
  );
}
