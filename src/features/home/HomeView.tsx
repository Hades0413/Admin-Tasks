import { AlertTriangle, Bot, CheckCircle2, Cpu, Download, EyeOff, Gamepad2, HardDrive, KeyRound, Loader2, MemoryStick, RefreshCw, RotateCcw, ShieldCheck, X } from "lucide-react";
import { useEffect, useState } from "react";

import { api, errorMessage, type MemoryHog, type SecurityReport, type UpdateSource } from "../../api";
import { PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";
import { askAi } from "../../lib/askAi";
import { getIgnoredWarnings, setIgnoredWarnings, type IgnoredWarning } from "../../lib/prefs";
import { Modal } from "../../components/Modal";

/** Pestañas a las que lleva cada aviso. */
export type HomeTarget = "security" | "updates" | "space" | "identity" | "modes" | "services" | "maintenance" | "disks" | "backups";

interface Warning {
  /** Identificador estable (para poder ignorarlo). */
  key: string;
  text: string;
  target: HomeTarget;
  action: string;
}

const LOW_DISK_PERCENT = 10;

/** Vista general: lo importante del equipo de un vistazo, con acceso directo para resolver cada aviso. */
export function HomeView({ active, securityReport, onSecurityReport, onOpen }: { active: boolean; securityReport: SecurityReport | null; onSecurityReport: (r: SecurityReport) => void; onOpen: (t: HomeTarget) => void }) {
  const toast = useToast();
  const { data: health, refresh: refreshHealth } = usePolling(api.health.summary, 30_000, active);
  const { data: mode } = usePolling(api.modes.current, 10_000, active);
  const { data: disks } = usePolling(api.system.disks, 60_000, active);
  const { data: identity } = usePolling(api.identity.get, null, active);
  // Discos con errores y estado de las copias: baratos, cada 5 min.
  const { data: blockDisks } = usePolling(api.disks.list, 300_000, active);
  const { data: backup } = usePolling(api.backup.status, 300_000, active);
  const [updates, setUpdates] = useState<UpdateSource[] | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [closing, setClosing] = useState<MemoryHog | null>(null);
  const [ignored, setIgnored] = useState<IgnoredWarning[]>(getIgnoredWarnings);
  const [ignoring, setIgnoring] = useState<Warning | null>(null);
  const [reason, setReason] = useState("");
  const [showIgnored, setShowIgnored] = useState(false);
  const saveIgnored = (list: IgnoredWarning[]) => {
    setIgnored(list);
    setIgnoredWarnings(list);
  };

  // Al abrir, se acepta un resultado de hasta 30 min; «Actualizar» fuerza uno nuevo.
  const checkUpdates = async (fresh = false) => {
    setCheckingUpdates(true);
    try {
      setUpdates(await api.updates.check(fresh ? 0 : 1800));
    } catch (err) {
      toast.push("error", "No se pudieron comprobar las actualizaciones", errorMessage(err));
    } finally {
      setCheckingUpdates(false);
    }
  };

  const scanSecurity = async () => {
    setScanning(true);
    try {
      onSecurityReport(await api.security.scan(1800));
    } catch (err) {
      toast.push("error", "No se pudo analizar la seguridad", errorMessage(err));
    } finally {
      setScanning(false);
    }
  };

  // Una vez por sesión: actualizaciones y auditoría (si aún no se hizo en la pestaña Seguridad).
  useEffect(() => {
    if (!active) return;
    if (updates === null && !checkingUpdates) void checkUpdates();
    if (securityReport === null && !scanning) void scanSecurity();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  const closeApp = async () => {
    const hog = closing;
    if (!hog) return;
    setClosing(null);
    // Cierre ordenado (SIGTERM): la app puede guardar su estado.
    await Promise.allSettled(hog.pids.map((pid) => api.processes.kill(pid, "terminate")));
    toast.push("success", `${hog.name}: cierre solicitado`);
    window.setTimeout(() => void refreshHealth(), 1500);
  };

  const pending = (updates ?? []).reduce((a, s) => a + s.items.length, 0);
  const securityUpdates = (updates ?? []).reduce((a, s) => a + s.items.filter((i) => i.security).length, 0);
  const lowDisks = (disks ?? []).filter((d) => !d.removable && d.total > 0 && (d.available / d.total) * 100 < LOW_DISK_PERCENT);
  const minFree = (disks ?? []).filter((d) => !d.removable && d.total > 0).reduce((m, d) => Math.min(m, (d.available / d.total) * 100), 100);
  const criticalFindings = (securityReport?.findings ?? []).filter((f) => f.status === "fail" && (f.severity === "critical" || f.severity === "high"));

  const warnings: Warning[] = [];
  if (securityUpdates > 0) warnings.push({ key: "updates:security", text: `${securityUpdates} actualizaciones de seguridad pendientes`, target: "updates", action: "Actualizar" });
  else if (pending > 0) warnings.push({ key: "updates:pending", text: `${pending} actualizaciones pendientes`, target: "updates", action: "Ver" });
  for (const f of criticalFindings) warnings.push({ key: `security:${f.checkId}`, text: `Seguridad: ${f.title}`, target: "security", action: "Revisar" });
  for (const w of identity?.warnings ?? []) warnings.push({ key: `identity:${w}`, text: w, target: "identity", action: "Revisar" });
  for (const d of lowDisks) warnings.push({ key: `disk:${d.mountPoint}`, text: `Queda poco espacio en ${d.mountPoint} (${formatBytes(d.available)} libres)`, target: "space", action: "Analizar" });
  for (const u of health?.failedUnits ?? []) warnings.push({ key: `service:${u}`, text: `Servicio fallido: ${u}`, target: "services", action: "Ver" });
  if (health?.rebootRequired) warnings.push({ key: "reboot", text: "Hay actualizaciones que necesitan reiniciar el equipo", target: "updates", action: "Ver" });
  if ((health?.memoryPressure ?? 0) > 10) warnings.push({ key: "memory", text: `La memoria se está quedando corta (presión ${health?.memoryPressure?.toFixed(0)} %): cierra alguna app de la lista de abajo`, target: "modes", action: "Modos" });

  for (const d of blockDisks ?? []) {
    if (d.ioErrors > 0) warnings.push({ key: `disk-io:${d.name}`, text: `El disco ${d.model ?? d.name} tiene ${d.ioErrors} error(es) de lectura: puede estar fallando, copia lo importante`, target: "disks", action: "Rescatar" });
  }
  if (backup) {
    const days = backup.last?.lastOkMs ? Math.floor((Date.now() - backup.last.lastOkMs) / 86_400_000) : null;
    if (!backup.initialized) warnings.push({ key: "backup:none", text: "Aún no tienes copias de seguridad de tu carpeta personal", target: "backups", action: "Configurar" });
    else if (backup.last && !backup.last.ok && backup.last.attemptMs > 0) warnings.push({ key: "backup:failed", text: `La última copia falló: ${backup.last.message}`, target: "backups", action: "Ver" });
    else if (days !== null && days > 7) warnings.push({ key: "backup:stale", text: `Tu última copia de seguridad es de hace ${days} días`, target: "backups", action: "Copiar ahora" });
    if (backup.initialized && backup.repoNeedsAutomount && backup.settings.schedule !== "off") warnings.push({ key: "backup:automount", text: "El disco de las copias no se monta solo al arrancar: las copias programadas fallarán si no lo abres antes", target: "disks", action: "Discos" });
  }

  const visibleWarnings = warnings.filter((w) => !ignored.some((i) => i.key === w.key));

  return (
    <section className="view">
      <PageHeader title="Inicio" subtitle="El estado de tu equipo y lo que necesita tu atención">
        <button className="btn" onClick={() => void Promise.all([refreshHealth(), checkUpdates(true)])} disabled={checkingUpdates}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>

      <div className="stats-cards">
        <Stat icon={<ShieldCheck size={16} />} label="Seguridad" value={securityReport ? `${securityReport.score}/100` : scanning ? "…" : "—"} onClick={() => onOpen("security")} />
        <Stat icon={<Download size={16} />} label="Actualizaciones" value={updates ? String(pending) : checkingUpdates ? "…" : "—"} onClick={() => onOpen("updates")} />
        <Stat icon={<HardDrive size={16} />} label="Espacio libre" value={disks ? `${minFree.toFixed(0)} %` : "…"} onClick={() => onOpen("space")} />
        <Stat icon={<Cpu size={16} />} label="Temperatura CPU" value={health?.cpuTempC != null ? `${health.cpuTempC.toFixed(0)} °C` : "—"} />
        <Stat icon={<Gamepad2 size={16} />} label="Modo" value={mode?.profileName ?? "Normal"} onClick={() => onOpen("modes")} />
      </div>

      <div className="card">
        <h3>Avisos</h3>
        {visibleWarnings.length === 0 ? (
          <p className="ok-text">
            <CheckCircle2 size={15} /> {checkingUpdates || scanning ? "Comprobando…" : "Todo en orden."}
          </p>
        ) : (
          <ul className="version-list">
            {visibleWarnings.map((w, i) => (
              <li key={i}>
                <div className="version-main">
                  <AlertTriangle size={14} className="warn-text" /> <span>{w.text}</span>
                </div>
                <div className="version-actions">
                  <button className="btn btn-small" onClick={() => onOpen(w.target)}>
                    {w.action}
                  </button>
                  <button className="icon-btn" title="Explicar con el Asistente IA" aria-label="Explicar con el Asistente IA" onClick={() => askAi(`Explícame en lenguaje sencillo este aviso de mi equipo, qué riesgo tiene y qué debería hacer (sin instalar nada si no hace falta): «${w.text}»`)}>
                    <Bot size={14} />
                  </button>
                  <button className="icon-btn" title="Ignorar este aviso (asumido a propósito)" aria-label="Ignorar este aviso (asumido a propósito)" onClick={() => { setReason(""); setIgnoring(w); }}>
                    <EyeOff size={14} />
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>

      {ignored.length > 0 && (
        <button className="link-btn small" onClick={() => setShowIgnored((v) => !v)}>
          <EyeOff size={13} /> {ignored.length} aviso(s) ignorado(s) {showIgnored ? "▲" : "▼"}
        </button>
      )}
      {showIgnored && (
        <ul className="version-list">
          {ignored.map((i) => (
            <li key={i.key}>
              <div className="version-main">
                <span>{i.text}</span>
              </div>
              <div className="muted small">Motivo: {i.reason || "—"}</div>
              <div className="version-actions">
                <button className="icon-btn" title="Volver a mostrar" aria-label="Volver a mostrar" onClick={() => saveIgnored(ignored.filter((x) => x.key !== i.key))}>
                  <RotateCcw size={14} />
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}

      <div className="card">
        <h3>
          <MemoryStick size={16} /> Apps que más memoria usan
        </h3>
        <p className="muted small">Memoria real de cada app (la compartida se reparte entre los procesos). Linux usa la RAM libre como caché y la libera sola cuando hace falta: no hace falta «limpiarla».</p>
        <ul className="version-list">
          {(health?.topMemory ?? []).map((h) => (
            <li key={h.name}>
              <div className="version-main">
                <strong>{h.name}</strong>
                <span className="mono small">{formatBytes(h.pssBytes)}</span>
                {h.pids.length > 1 && <span className="muted small">{h.pids.length} procesos</span>}
              </div>
              <div className="version-actions">
                <button className="icon-btn" title={`Cerrar ${h.name}`} aria-label={`Cerrar ${h.name}`} onClick={() => setClosing(h)}>
                  <X size={14} />
                </button>
              </div>
            </li>
          ))}
          {!health && (
            <li>
              <div className="version-main">
                <Loader2 size={14} className="spin" /> Midiendo…
              </div>
            </li>
          )}
        </ul>
      </div>

      {identity && identity.warnings.length === 0 && (
        <p className="muted small">
          <KeyRound size={13} /> Identidad sin avisos: agente SSH {identity.agent.kind}, {identity.git.commitsSigned ? "commits firmados" : "commits sin firmar"}, GitHub CLI {identity.ghStorage === "keyring" ? "en el llavero" : identity.ghStorage ?? "sin sesión"}.
        </p>
      )}

      <Modal
        open={ignoring !== null}
        title="Ignorar este aviso"
        onClose={() => setIgnoring(null)}
        footer={
          <button
            className="btn btn-primary"
            onClick={() => {
              if (ignoring) saveIgnored([...ignored, { key: ignoring.key, text: ignoring.text, reason: reason.trim(), at: Date.now() }]);
              setIgnoring(null);
            }}
          >
            Ignorar
          </button>
        }
      >
        <p>{ignoring?.text}</p>
        <p className="muted small">Úsalo solo para avisos que asumes a propósito (p. ej. «Secure Boot no es viable en esta placa»). Puedes volver a mostrarlo cuando quieras.</p>
        <input className="input" value={reason} maxLength={200} placeholder="Motivo (recomendado)" onChange={(e) => setReason(e.target.value)} style={{ width: "100%" }} />
      </Modal>

      <ConfirmDialog open={closing !== null} title={`¿Cerrar ${closing?.name}?`} confirmLabel="Cerrar" onConfirm={() => void closeApp()} onCancel={() => setClosing(null)}>
        <p>Se le pedirá que se cierre de forma ordenada (como al apagar el equipo). Guarda antes tu trabajo.</p>
      </ConfirmDialog>
    </section>
  );
}

function Stat({ icon, label, value, onClick }: { icon: React.ReactNode; label: string; value: string; onClick?: () => void }) {
  const content = (
    <>
      <span className="muted small">
        {icon} {label}
      </span>
      <strong className="big-number">{value}</strong>
    </>
  );
  return onClick ? (
    <button className="stat-card" onClick={onClick} title={`Abrir ${label}`}>
      {content}
    </button>
  ) : (
    <div className="stat-card">{content}</div>
  );
}
