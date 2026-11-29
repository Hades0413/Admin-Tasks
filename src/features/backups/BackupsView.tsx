import { AlertTriangle, ArchiveRestore, CheckCircle2, Eye, KeyRound, Loader2, Play, RefreshCw, ShieldCheck, Square, Wrench } from "lucide-react";
import { useEffect, useMemo, useState } from "react";

import { api, type BackupSettings, type BackupSnapshot } from "../../api";
import { ErrorBanner, Meter, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { useJob } from "../../hooks/useJob";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });
const ago = (ms: number) => {
  const d = Math.floor((Date.now() - ms) / 86_400_000);
  return d <= 0 ? "hoy" : d === 1 ? "ayer" : `hace ${d} días`;
};

/** Copias de seguridad cifradas de tu carpeta personal con restic. */
export function BackupsView({ active, onOpenDisks }: { active: boolean; onOpenDisks: () => void }) {
  const toast = useToast();
  const { data: status, error, refresh } = usePolling(api.backup.status, null, active);
  const { data: blockDisks } = usePolling(api.disks.list, null, active);
  const { job, follow } = useJob("backup", active);
  const { job: restoreJob, follow: followRestore } = useJob("restore", active);
  const [draft, setDraft] = useState<BackupSettings | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [password, setPassword] = useState<string | null>(null);
  const [existingPw, setExistingPw] = useState("");
  const [snapshots, setSnapshots] = useState<BackupSnapshot[] | null>(null);
  const [restoring, setRestoring] = useState<BackupSnapshot | null>(null);
  const [restorePath, setRestorePath] = useState("");
  const [checkResult, setCheckResult] = useState<string | null>(null);

  // Destino sugerido: el disco de datos montado con más espacio libre.
  const suggestion = useMemo(() => {
    const parts = (blockDisks ?? []).flatMap((d) => d.partitions.map((p) => ({ ...p, failing: d.ioErrors > 0 })));
    const best = parts.filter((p) => !p.system && p.mountpoint && !p.failing && p.available).sort((a, b) => (b.available ?? 0) - (a.available ?? 0))[0];
    return best?.mountpoint ? `${best.mountpoint}/copias-admin-tasks` : "";
  }, [blockDisks]);

  useEffect(() => {
    if (status && !draft) setDraft(status.settings);
  }, [status, draft]);
  // Destino sugerido mientras no haya uno elegido.
  useEffect(() => {
    if (draft && !draft.repo && suggestion && !status?.initialized) setDraft({ ...draft, repo: suggestion });
  }, [suggestion]); // eslint-disable-line react-hooks/exhaustive-deps

  // Al terminar una copia, refrescar estado y versiones.
  useEffect(() => {
    if (job && !job.running && job.ok !== null) void refresh();
  }, [job?.running]); // eslint-disable-line react-hooks/exhaustive-deps


  const run = async (key: string, fn: () => Promise<unknown>, ok?: string) => {
    setBusy(key);
    try {
      await fn();
      if (ok) toast.push("success", ok);
      await refresh();
    } catch (err) {
      notifyError(toast, err, "No se pudo completar");
    } finally {
      setBusy(null);
    }
  };

  const create = (repo: string) =>
    run("init", async () => {
      if (!draft) return;
      await api.backup.configure({ ...draft, repo });
      setDraft({ ...draft, repo });
      const msg = await api.backup.init();
      toast.push("success", msg);
      setPassword(await api.backup.revealPassword());
    });

  const useExisting = (repo: string) =>
    run("existing", async () => {
      if (!draft) return;
      await api.backup.setPassword(existingPw);
      setExistingPw("");
      await api.backup.configure({ ...draft, repo });
      setDraft({ ...draft, repo });
      toast.push("success", await api.backup.init());
    });

  const saveConfig = (next: BackupSettings, msg = "Configuración guardada") =>
    run("save", async () => {
      const s = await api.backup.configure(next);
      setDraft(s.settings);
    }, msg);

  const startBackup = () =>
    run("start", async () => {
      await api.backup.start();
      follow();
    });

  const loadSnapshots = () => run("snapshots", async () => setSnapshots(await api.backup.snapshots()));

  const restore = () =>
    run("restore", async () => {
      const r = restoring;
      if (!r) return;
      setRestoring(null);
      const target = await api.backup.restore(r.id, restorePath.trim() || null);
      setRestorePath("");
      toast.push("info", "Restaurando…", `En ${target}`);
      followRestore();
    });

  const install = () => run("install", async () => {
    const r = await api.tools.install("restic");
    if (!r.ok) throw new Error(r.message);
  }, "restic instalado");

  if (!status || !draft) {
    return (
      <section className="view">
        <PageHeader title="Copias de seguridad" subtitle="Copias cifradas y automáticas de tu carpeta personal" />
        {error ? <ErrorBanner error={error} /> : <p className="muted">Cargando…</p>}
      </section>
    );
  }

  const configured = status.initialized;
  const running = job?.running ?? false;

  return (
    <section className="view">
      <PageHeader title="Copias de seguridad" subtitle="Copias cifradas y automáticas de tu carpeta personal, con versiones para recuperar archivos">
        <button className="btn" onClick={() => void refresh()}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>

      {!configured && (
        <div className="card">
          <h3>Configura tus copias en 3 pasos</h3>
          <ol className="setup-steps">
            <li className={status.resticInstalled ? "is-done" : undefined}>
              <strong>Instalar restic</strong> <span className="muted small">(repositorios de Ubuntu)</span>
              {status.resticInstalled ? (
                <span className="ok-text small">
                  <CheckCircle2 size={13} /> Instalado
                </span>
              ) : (
                <button className="btn btn-small btn-primary" disabled={busy !== null} onClick={() => void install()}>
                  {busy === "install" ? <Loader2 size={13} className="spin" /> : null} Instalar
                </button>
              )}
            </li>
            <li>
              <strong>Elegir dónde guardarlas</strong>
              <span className="muted small">Mejor en otro disco (si el del sistema falla, las copias siguen ahí). Van cifradas, así que el disco no necesita estar cifrado.</span>
              <div className="inline-form">
                <input className="input mono" value={draft.repo} placeholder="/media/tu-usuario/DiscoDeDatos/copias" onChange={(e) => setDraft({ ...draft, repo: e.target.value })} />
                <button className="btn btn-small btn-primary" disabled={!status.resticInstalled || busy !== null || !draft.repo.trim()} onClick={() => void create(draft.repo.trim())}>
                  {busy === "init" ? <Loader2 size={13} className="spin" /> : null} Crear copias cifradas
                </button>
              </div>
              <details className="small">
                <summary>Ya tengo un repositorio de copias (p. ej. tras reinstalar)</summary>
                <div className="inline-form">
                  <input className="input" type="password" autoComplete="off" placeholder="Contraseña del repositorio" value={existingPw} onChange={(e) => setExistingPw(e.target.value)} />
                  <button className="btn btn-small" disabled={existingPw.length < 12 || !draft.repo.trim() || busy !== null} onClick={() => void useExisting(draft.repo)}>
                    Usar
                  </button>
                </div>
                <span className="muted small">Escribe arriba la carpeta del repositorio y aquí su contraseña.</span>
              </details>
            </li>
            <li>
              <strong>Guardar la contraseña en tu gestor (KeePassXC)</strong>
              <span className="muted small">Se genera sola y se guarda en el llavero del escritorio. Te la mostraremos una vez: sin ella, las copias no se pueden recuperar si reinstalas.</span>
            </li>
          </ol>
        </div>
      )}

      {configured && (
        <>
          <div className="card">
            <header className="row-between">
              <div>
                <h3>
                  <ShieldCheck size={16} /> {status.last?.lastOkMs ? `Última copia: ${ago(status.last.lastOkMs)}` : "Aún no hay ninguna copia"}
                </h3>
                <span className="muted small">
                  {status.settings.repo} · {status.settings.schedule === "off" ? "sin programar" : status.settings.schedule === "daily" ? "cada día" : "cada semana"}
                  {status.timerActive ? " · programada" : ""}
                </span>
              </div>
              <div className="btn-group">
                {running ? (
                  <button className="btn btn-small" onClick={() => void api.jobs.cancel("backup")}>
                    <Square size={13} /> Cancelar
                  </button>
                ) : (
                  <button className="btn btn-small btn-primary" disabled={busy !== null || !status.reachable} onClick={() => void startBackup()} title={status.reachable ? undefined : "El disco de las copias no está montado"}>
                    <Play size={13} /> Copiar ahora
                  </button>
                )}
              </div>
            </header>
            {!status.reachable && (
              <p className="banner banner-warn small">
                <AlertTriangle size={14} /> No se encuentra la carpeta de las copias: monta su disco.{" "}
                <button className="btn btn-small" onClick={onOpenDisks}>
                  Discos
                </button>
              </p>
            )}
            {status.repoNeedsAutomount && status.settings.schedule !== "off" && (
              <p className="banner banner-warn small">
                <AlertTriangle size={14} /> Ese disco no se monta solo al arrancar: activa «Montar al iniciar» en Discos para que las copias programadas funcionen.{" "}
                <button className="btn btn-small" onClick={onOpenDisks}>
                  Discos
                </button>
              </p>
            )}
            {running && job && (
              <>
                <Meter value={(job.progress ?? 0) * 100} />
                <p className="muted small">{job.message}</p>
              </>
            )}
            {!running && status.last && status.last.attemptMs > 0 && (
              <p className={status.last.ok ? "small" : "warn-text small"}>
                {when(status.last.attemptMs)} · {status.last.message}
                {status.last.ok && status.last.totalBytes > 0 && ` · ${formatBytes(status.last.totalBytes)} revisados`}
              </p>
            )}
            {job && !job.running && job.problems.length > 0 && (
              <details className="small">
                <summary>{job.problems.length} archivo(s) no se pudieron leer</summary>
                <pre className="log-box small-box">{job.problems.join("\n")}</pre>
              </details>
            )}
          </div>

          <div className="card">
            <h3>Programación y versiones que se guardan</h3>
            <div className="form-stack">
              <div className="form-row">
                <span className="form-label">Copia automática</span>
                <div className="btn-group">
                  {(["off", "daily", "weekly"] as const).map((s) => (
                    <button key={s} className={`btn btn-small ${draft.schedule === s ? "btn-primary" : ""}`} disabled={busy !== null} onClick={() => void saveConfig({ ...draft, schedule: s }, s === "off" ? "Copias automáticas desactivadas" : "Copias programadas")}>
                      {s === "off" ? "Desactivada" : s === "daily" ? "Cada día" : "Cada semana"}
                    </button>
                  ))}
                </div>
                <span className="muted small">Se hace en segundo plano con la prioridad más baja; si el equipo estaba apagado, se hace al encenderlo.</span>
              </div>
              <div className="form-row">
                <span className="form-label">Versiones a conservar</span>
                <div className="inline-form keep-row">
                  <NumberInput label="diarias" value={draft.keep_daily} min={1} max={60} onChange={(v) => setDraft({ ...draft, keep_daily: v })} />
                  <NumberInput label="semanales" value={draft.keep_weekly} min={0} max={52} onChange={(v) => setDraft({ ...draft, keep_weekly: v })} />
                  <NumberInput label="mensuales" value={draft.keep_monthly} min={0} max={60} onChange={(v) => setDraft({ ...draft, keep_monthly: v })} />
                </div>
              </div>
              <div className="form-row">
                <span className="form-label">Qué se copia (una carpeta por línea)</span>
                <textarea className="input code-editor small-editor" value={draft.paths.join("\n")} onChange={(e) => setDraft({ ...draft, paths: e.target.value.split("\n") })} />
              </div>
              <div className="form-row">
                <span className="form-label">Excluir (cachés y cosas que se pueden volver a descargar)</span>
                <textarea className="input code-editor" value={draft.excludes.join("\n")} onChange={(e) => setDraft({ ...draft, excludes: e.target.value.split("\n") })} />
              </div>
              <div className="btn-group">
                <button className="btn btn-primary" disabled={busy !== null} onClick={() => void saveConfig({ ...draft, paths: draft.paths.map((p) => p.trim()).filter(Boolean), excludes: draft.excludes.map((p) => p.trim()).filter(Boolean) })}>
                  Guardar
                </button>
              </div>
            </div>
          </div>

          <div className="card">
            <header className="row-between">
              <h3>
                <ArchiveRestore size={16} /> Versiones guardadas
              </h3>
              <button className="btn btn-small" disabled={busy !== null} onClick={() => void loadSnapshots()}>
                {busy === "snapshots" ? <Loader2 size={13} className="spin" /> : <RefreshCw size={13} />} {snapshots ? "Actualizar" : "Ver versiones"}
              </button>
            </header>
            {restoreJob && (
              <p className={restoreJob.running ? "muted small" : restoreJob.ok ? "ok-text small" : "warn-text small"}>
                {restoreJob.running ? <Loader2 size={13} className="spin" /> : null} {restoreJob.running ? "Restaurando…" : restoreJob.summary}
              </p>
            )}
            {snapshots && snapshots.length === 0 && <p className="muted small">Aún no hay versiones.</p>}
            {snapshots && snapshots.length > 0 && (
              <ul className="version-list">
                {snapshots.map((s) => (
                  <li key={s.id}>
                    <div className="version-main">
                      <strong>{new Date(s.time).toLocaleString()}</strong>
                      <span className="tag mono">{s.shortId}</span>
                    </div>
                    <div className="muted small">{s.paths.join(", ")}</div>
                    <div className="version-actions">
                      <button className="btn btn-small" disabled={restoreJob?.running} onClick={() => setRestoring(s)}>
                        Restaurar…
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="card">
            <h3>
              <Wrench size={16} /> Herramientas
            </h3>
            <div className="btn-group">
              <button className="btn btn-small" disabled={busy !== null} onClick={() => void run("check", async () => {
                const [ok, out] = await api.backup.check();
                setCheckResult(`${ok ? "✓ El repositorio está bien" : "✗ Se encontraron problemas"}\n\n${out}`);
              })}>
                {busy === "check" ? <Loader2 size={13} className="spin" /> : <ShieldCheck size={13} />} Comprobar integridad
              </button>
              <button className="btn btn-small" disabled={busy !== null} onClick={() => void run("reveal", async () => setPassword(await api.backup.revealPassword()))}>
                <Eye size={13} /> Ver contraseña
              </button>
            </div>
          </div>
        </>
      )}

      <Modal open={password !== null} title={<><KeyRound size={16} /> Guarda esta contraseña</>} onClose={() => setPassword(null)} footer={<button className="btn btn-primary" onClick={() => setPassword(null)}>Ya la guardé</button>}>
        <p>Guárdala en KeePassXC (por ejemplo, entrada «Copias Admin Tasks»). Sin ella no podrás recuperar las copias si reinstalas el sistema.</p>
        <div className="inline-form">
          <input className="input mono" readOnly value={password ?? ""} onFocus={(e) => e.target.select()} />
          <button className="btn" onClick={() => password && void navigator.clipboard.writeText(password).then(() => toast.push("success", "Copiada: pégala en KeePassXC y borra el portapapeles"))}>
            Copiar
          </button>
        </div>
      </Modal>

      <ConfirmDialog open={restoring !== null} title="Restaurar esta versión" confirmLabel="Restaurar" onConfirm={() => void restore()} onCancel={() => setRestoring(null)}>
        <p>Se restaurará en una carpeta nueva dentro de <span className="mono">~/Restaurado/</span>: nunca se sobrescriben tus archivos actuales.</p>
        <label className="form-row">
          <span className="form-label">Solo esta carpeta o archivo (opcional)</span>
          <input className="input mono" placeholder="/home/usuario/Documentos/proyecto" value={restorePath} onChange={(e) => setRestorePath(e.target.value)} />
        </label>
      </ConfirmDialog>

      <Modal open={checkResult !== null} title="Comprobación del repositorio" onClose={() => setCheckResult(null)}>
        <pre className="log-box small-box">{checkResult}</pre>
      </Modal>
    </section>
  );
}

function NumberInput({ label, value, min, max, onChange }: { label: string; value: number; min: number; max: number; onChange: (v: number) => void }) {
  return (
    <label className="keep-field">
      <input className="input input-num" type="number" min={min} max={max} value={value} onChange={(e) => onChange(Math.max(min, Math.min(max, Number(e.target.value) || min)))} />
      <span className="muted small">{label}</span>
    </label>
  );
}
