import { Bug, CheckCircle2, ChevronDown, Copy, Loader2, ScanSearch, ShieldCheck, Wand2, XCircle } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";

import { api, ApiError, errorMessage, type Finding, type ImageScan, type SecurityReport, type Severity, type TaskReport } from "../../api";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { LevelsPanel } from "./LevelsPanel";
import { EmptyState, ErrorBanner, PageHeader } from "../../components/Common";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { formatDateTime } from "../../lib/format";

const SEVERITY_LABEL: Record<Severity, string> = {
  critical: "Crítico",
  high: "Alto",
  medium: "Medio",
  low: "Bajo",
  info: "Info",
};

const SEVERITIES: Severity[] = ["critical", "high", "medium", "low"];
type Tab = "findings" | "level" | "deep";
type Filter = Severity | "pass" | "all";

interface Props {
  active: boolean;
  report: SecurityReport | null;
  onReport: (report: SecurityReport) => void;
}

export function SecurityView({ active, report, onReport }: Props) {
  const toast = useToast();
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [tab, setTab] = useState<Tab>("findings");
  const [filter, setFilter] = useState<Filter>("all");

  const scan = async () => {
    setScanning(true);
    setError(null);
    try {
      const result = await api.security.scan();
      onReport(result);
      toast.push("success", "Análisis completado", `${result.findings.filter((f) => f.status === "fail").length} problemas encontrados`);
    } catch (err) {
      setError(err);
    } finally {
      setScanning(false);
    }
  };

  // Primer análisis automático al abrir la pestaña por primera vez.
  const autoScanned = useRef(false);
  useEffect(() => {
    if (active && !report && !autoScanned.current) {
      autoScanned.current = true;
      void scan();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, report]);

  const counts = useMemo(() => {
    const failing = report?.findings.filter((f) => f.status === "fail") ?? [];
    return {
      ...Object.fromEntries(SEVERITIES.map((s) => [s, failing.filter((f) => f.severity === s).length])),
      pass: report?.findings.filter((f) => f.status === "pass").length ?? 0,
    } as Record<Severity | "pass", number>;
  }, [report]);

  const visible = useMemo(() => {
    const all = report?.findings ?? [];
    if (filter === "all") return all;
    if (filter === "pass") return all.filter((f) => f.status === "pass");
    return all.filter((f) => f.status === "fail" && f.severity === filter);
  }, [report, filter]);

  return (
    <section className="view">
      <PageHeader
        title="Seguridad"
        subtitle={report ? `Último análisis: ${formatDateTime(report.generatedAtMs)} · ${(report.durationMs / 1000).toFixed(1)} s` : "Auditoría local de solo lectura: no modifica nada"}
      >
        <div className="segmented" role="tablist">
          <button className={tab === "findings" ? "is-active" : ""} onClick={() => setTab("findings")}>
            Hallazgos
          </button>
          <button className={tab === "level" ? "is-active" : ""} onClick={() => setTab("level")}>
            Nivel de seguridad
          </button>
          <button className={tab === "deep" ? "is-active" : ""} onClick={() => setTab("deep")}>
            Escaneo profundo
          </button>
        </div>
        <button className="btn btn-primary" onClick={() => void scan()} disabled={scanning}>
          {scanning ? <Loader2 size={16} className="spin" /> : <ScanSearch size={16} />}
          {scanning ? "Analizando…" : report ? "Volver a analizar" : "Analizar ahora"}
        </button>
      </PageHeader>

      <ErrorBanner error={error} />

      {tab === "level" ? (
        <LevelsPanel onApplied={() => void scan()} />
      ) : tab === "deep" ? (
        <DeepScan />
      ) : !report ? (
        <EmptyState icon={<ShieldCheck size={36} />} title="Aún no hay análisis">
          <p>Revisa cortafuegos, puertos expuestos, contenedores, claves SSH, secretos en historiales, .env, Secure Boot, cifrado, kernel, actualizaciones y servicios de acceso remoto.</p>
          <button className="btn btn-primary" onClick={() => void scan()} disabled={scanning}>
            <ScanSearch size={16} /> Analizar ahora
          </button>
        </EmptyState>
      ) : (
        <>
          <div className="score-row">
            <ScoreGauge score={report.score} />
            <div className="severity-tiles">
              {SEVERITIES.map((s) => (
                <button key={s} className={`sev-tile sev-${s} ${filter === s ? "is-active" : ""}`} onClick={() => setFilter(filter === s ? "all" : s)}>
                  <strong>{counts[s]}</strong>
                  <span>{SEVERITY_LABEL[s]}</span>
                </button>
              ))}
              <button className={`sev-tile sev-pass ${filter === "pass" ? "is-active" : ""}`} onClick={() => setFilter(filter === "pass" ? "all" : "pass")}>
                <strong>{counts.pass}</strong>
                <span>Correctos</span>
              </button>
            </div>
          </div>
          <div className="findings">
            {visible.map((f) => (
              <FindingCard key={`${f.checkId}-${f.title}`} finding={f} onFixed={() => void scan()} />
            ))}
          </div>
        </>
      )}
    </section>
  );
}

function ScoreGauge({ score }: { score: number }) {
  const tone = score >= 80 ? "ok" : score >= 50 ? "warn" : "bad";
  const r = 42;
  const c = 2 * Math.PI * r;
  return (
    <div className={`gauge gauge-${tone}`} role="img" aria-label={`Puntuación ${score} de 100`}>
      <svg viewBox="0 0 100 100">
        <circle cx="50" cy="50" r={r} className="gauge-track" />
        <circle cx="50" cy="50" r={r} className="gauge-value" strokeDasharray={`${(score / 100) * c} ${c}`} transform="rotate(-90 50 50)" />
      </svg>
      <div className="gauge-label">
        <strong>{score}</strong>
        <span>/ 100</span>
      </div>
    </div>
  );
}

function FindingCard({ finding: f, onFixed }: { finding: Finding; onFixed: () => void }) {
  const toast = useToast();
  const [open, setOpen] = useState(f.status === "fail" && (f.severity === "critical" || f.severity === "high"));
  const [confirmFix, setConfirmFix] = useState(false);
  const [fixing, setFixing] = useState(false);

  const applyFix = async () => {
    if (!f.fix) return;
    setConfirmFix(false);
    setFixing(true);
    try {
      const r = await api.security.applyFix(f.fix);
      toast.push(r.ok ? "success" : "error", r.message);
      if (r.ok) onFixed();
    } catch (err) {
      const rejected = err instanceof ApiError && err.kind === "authRejected";
      toast.push(rejected ? "info" : "error", rejected ? "Arreglo cancelado" : "No se pudo aplicar", rejected ? undefined : errorMessage(err));
    } finally {
      setFixing(false);
    }
  };
  const expandable = f.details.length > 0 || f.remediation || f.commands.length > 0;

  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast.push("success", "Comando copiado");
    } catch (err) {
      toast.push("error", "No se pudo copiar", errorMessage(err));
    }
  };

  const sevClass = f.status === "pass" ? "pass" : f.status === "error" ? "error" : f.severity;

  return (
    <article className={`finding finding-${sevClass}`}>
      <button className="finding-head" onClick={() => expandable && setOpen(!open)} aria-expanded={open} disabled={!expandable}>
        {f.status === "pass" ? (
          <CheckCircle2 size={18} className="ok-icon" />
        ) : f.status === "error" ? (
          <XCircle size={18} className="muted" />
        ) : (
          <span className={`badge badge-${f.severity}`}>{SEVERITY_LABEL[f.severity]}</span>
        )}
        <div className="finding-title">
          <strong>{f.title}</strong>
          <span className="muted small">
            {f.category} · {f.summary}
          </span>
        </div>
        {expandable && <ChevronDown size={18} className={`chevron ${open ? "is-open" : ""}`} />}
      </button>
      {open && expandable && (
        <div className="finding-body">
          {f.details.length > 0 && (
            <ul className="details">
              {f.details.map((d) => (
                <li key={d} className="mono small">
                  {d}
                </li>
              ))}
            </ul>
          )}
          {f.remediation && (
            <p>
              <strong>Cómo arreglarlo: </strong>
              {f.remediation}
            </p>
          )}
          {f.commands.map((cmd) => (
            <div key={cmd} className="command">
              <code>{cmd}</code>
              <button className="icon-btn" onClick={() => void copy(cmd)} title="Copiar comando">
                <Copy size={14} />
              </button>
            </div>
          ))}
          {f.fix && f.status === "fail" && (
            <div>
              <button className="btn btn-primary btn-small" disabled={fixing} onClick={() => setConfirmFix(true)}>
                {fixing ? <Loader2 size={13} className="spin" /> : <Wand2 size={13} />} {f.fixLabel ?? "Aplicar arreglo"}
              </button>
            </div>
          )}
          {f.commands.length > 0 && <p className="muted small">También puedes copiar los comandos y ejecutarlos tú mismo.</p>}
        </div>
      )}
      <ConfirmDialog
        open={confirmFix}
        title={f.fixLabel ?? "Aplicar arreglo"}
        confirmLabel="Aplicar"
        onConfirm={() => void applyFix()}
        onCancel={() => setConfirmFix(false)}
      >
        <p>{f.title}</p>
        {f.fix === "history-clean" && <p className="warn-text">Rota antes esas claves en su proveedor: borrarlas del historial no las invalida.</p>}
        {["enable-firewall", "kernel-hardening", "system-update", "disable-unneeded"].includes(f.fix ?? "") && (
          <p className="muted">Se pedirá tu contraseña mediante polkit.</p>
        )}
      </ConfirmDialog>
    </article>
  );
}

function DeepScan() {
  const toast = useToast();
  const { data: engine } = usePolling(api.security.trivyEngine, null);
  const [images, setImages] = useState<ImageScan[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [tool, setTool] = useState<string | null>(null);
  const [toolReport, setToolReport] = useState<TaskReport | null>(null);

  const scanImages = async () => {
    setScanning(true);
    try {
      setImages(await api.security.scanImages());
    } catch (err) {
      toast.push("error", "No se pudieron escanear las imágenes", errorMessage(err));
    } finally {
      setScanning(false);
    }
  };

  const runTool = async (action: "lynis" | "rkhunter") => {
    setTool(action);
    try {
      setToolReport(await api.maintenance.action(action));
    } catch (err) {
      notifyError(toast, err, "Error");
    } finally {
      setTool(null);
    }
  };

  return (
    <div className="deep-scan">
      <div className="service-grid">
        <article className="service-card">
          <header>
            <h3>
              <Bug size={16} /> Vulnerabilidades en imágenes Docker
            </h3>
          </header>
          <p className="service-desc">
            Analiza con Trivy las imágenes de los contenedores en ejecución (CVE altas y críticas).{" "}
            {engine === "docker" && "Se usará la imagen oficial aquasec/trivy (la primera vez descarga su base de datos)."}
            {engine === null && "Necesitas trivy o Docker instalado."}
          </p>
          <footer>
            <span />
            <button className="btn btn-primary btn-small" disabled={scanning || !engine} onClick={() => void scanImages()}>
              {scanning ? <Loader2 size={13} className="spin" /> : <ScanSearch size={13} />} {scanning ? "Analizando…" : "Analizar imágenes"}
            </button>
          </footer>
        </article>
        <article className="service-card">
          <header>
            <h3>
              <ShieldCheck size={16} /> Lynis
            </h3>
          </header>
          <p className="service-desc">Auditoría completa de endurecimiento del sistema con índice de 0 a 100. Requiere contraseña.</p>
          <footer>
            <span className="muted small mono">sudo apt install --no-install-recommends lynis</span>
            <button className="btn btn-small" disabled={tool !== null} onClick={() => void runTool("lynis")}>
              {tool === "lynis" ? <Loader2 size={13} className="spin" /> : <ScanSearch size={13} />} Ejecutar
            </button>
          </footer>
        </article>
        <article className="service-card">
          <header>
            <h3>
              <Bug size={16} /> rkhunter
            </h3>
          </header>
          <p className="service-desc">Busca rootkits, binarios del sistema modificados y puertas traseras conocidas. Requiere contraseña.</p>
          <footer>
            <span className="muted small mono">sudo apt install --no-install-recommends rkhunter</span>
            <button className="btn btn-small" disabled={tool !== null} onClick={() => void runTool("rkhunter")}>
              {tool === "rkhunter" ? <Loader2 size={13} className="spin" /> : <ScanSearch size={13} />} Ejecutar
            </button>
          </footer>
        </article>
      </div>

      {toolReport && (
        <div className="card">
          <div className="group-header">
            <h2>{toolReport.message}</h2>
            <button className="btn btn-small" onClick={() => setToolReport(null)}>
              Cerrar
            </button>
          </div>
          {toolReport.output && <pre className="log-box small-box">{toolReport.output}</pre>}
        </div>
      )}

      {images && (
        <div className="findings">
          {images.length === 0 && <p className="muted">No hay contenedores en ejecución.</p>}
          {images.map((img) => (
            <details key={img.image} className={`finding ${!img.ok ? "" : img.critical ? "finding-critical" : img.high ? "finding-high" : "finding-pass"}`}>
              <summary className="finding-head">
                {img.ok && img.critical + img.high === 0 ? <CheckCircle2 size={16} className="ok-icon" /> : <Bug size={16} />}
                <div className="finding-title">
                  <strong className="mono">{img.image}</strong>
                  <span className="muted small">
                    {img.ok ? `${img.critical} críticas · ${img.high} altas · ${img.fixable} con parche disponible` : img.error}
                  </span>
                </div>
              </summary>
              {img.top.length > 0 && (
                <div className="finding-body">
                  <table className="table">
                    <thead>
                      <tr>
                        <th>CVE</th>
                        <th>Paquete</th>
                        <th>Versión</th>
                        <th>Corregida en</th>
                      </tr>
                    </thead>
                    <tbody>
                      {img.top.map((v) => (
                        <tr key={`${v.id}-${v.package}`}>
                          <td>
                            <span className={`badge badge-${v.severity === "CRITICAL" ? "critical" : "high"}`}>{v.severity === "CRITICAL" ? "Crítica" : "Alta"}</span>{" "}
                            <span className="mono small">{v.id}</span>
                          </td>
                          <td className="mono small">{v.package}</td>
                          <td className="mono small">{v.installed}</td>
                          <td className="mono small">{v.fixed ?? "—"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                  <p className="muted small">Actualiza la etiqueta de la imagen en tu docker-compose y vuelve a levantarla.</p>
                </div>
              )}
            </details>
          ))}
        </div>
      )}
    </div>
  );
}
