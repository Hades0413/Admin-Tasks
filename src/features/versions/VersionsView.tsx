import { AlertTriangle, Check, Download, Eraser, Loader2, RefreshCw, Terminal, Trash2 } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, type ToolAction, type ToolchainInfo, type VersionInfo } from "../../api";
import { ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";

type Pending = { tool: ToolchainInfo; action: "uninstall" | "wipe"; version: VersionInfo };

export function VersionsView({ active }: { active: boolean }) {
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.toolchains.list, null, active);
  const { data: shell, mutate: setShell } = usePolling(api.toolchains.shell, null, active);
  const { data: managers } = usePolling(api.managers.list, null, active);
  const [busy, setBusy] = useState<string | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);
  const [askShell, setAskShell] = useState(false);
  const [output, setOutput] = useState<{ title: string; text: string } | null>(null);
  // La tarjeta de integración solo tiene sentido si alguna herramienta usa JAVA_HOME (sin mise).
  const needsShell = (data ?? []).some((t) => t.manager === "JAVA_HOME");

  const run = async (tool: ToolchainInfo, action: ToolAction, target: string, label: string) => {
    // Solo el método clásico (JAVA_HOME) necesita la integración; con mise no.
    if (tool.manager === "JAVA_HOME" && action === "use" && !shell?.enabled) {
      setAskShell(true);
      return;
    }
    setBusy(`${tool.id}:${target}:${action}`);
    try {
      const r = await api.toolchains.action(tool.id, action, target);
      toast.push(r.ok ? "success" : "error", r.message, r.freedBytes ? `${formatBytes(r.freedBytes)} liberados` : undefined);
      if (r.output && (!r.ok || action === "install" || action === "update")) setOutput({ title: label, text: r.output });
      await refresh();
    } catch (err) {
      notifyError(toast, err, `${label}: error`);
    } finally {
      setBusy(null);
    }
  };

  const enableShell = async () => {
    setAskShell(false);
    try {
      setShell(() => undefined);
      const s = await api.toolchains.setShell(true);
      setShell(() => s);
      toast.push("success", "Integración con la shell activada", "Ya puedes cambiar de versión de Java con un clic");
    } catch (err) {
      toast.push("error", "No se pudo activar", errorMessage(err));
    }
  };

  return (
    <section className="view">
      <PageHeader title="Versiones" subtitle="Elige qué versión de cada lenguaje usar, instala otras o libera espacio">
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>

      {needsShell && (
        <div className="card inline-card shell-card">
          <Terminal size={18} />
          <div>
            <strong>Integración con la shell {shell?.enabled ? "activa" : "desactivada"}</strong>
            <span className="muted small">
              {shell?.enabled
                ? `Las versiones elegidas aquí (JAVA_HOME…) se cargan desde ${shell.envFile}.`
                : "Añade una línea marcada al final de ~/.bashrc (con copia de seguridad) para cambiar JAVA_HOME sin editar archivos."}
            </span>
          </div>
          {shell && !shell.enabled && (
            <button className="btn btn-primary btn-small" onClick={() => setAskShell(true)}>
              Activar
            </button>
          )}
        </div>
      )}

      {managers && managers.managers.length > 0 && (
        <div className="card">
          <h3>Gestores de versiones detectados</h3>
          <div className="service-meta">
            {managers.managers.map((m) => (
              <span key={m.id} className={`tag ${m.activeInShell ? "tag-accent" : ""}`} title={`${m.path}${m.activeInShell ? " · se activa en la terminal" : " · no se activa en la terminal"}`}>
                {m.name}
                {m.languages.length > 0 && ` · ${m.languages.join(", ")}`}
              </span>
            ))}
          </div>
          {managers.conflicts.map((c) => (
            <p key={c.language} className="warn-text small">
              <AlertTriangle size={13} /> {c.message}
            </p>
          ))}
          {managers.conflicts.length === 0 && <p className="muted small">Sin conflictos: cada lenguaje lo gestiona un solo gestor activo en la terminal.</p>}
        </div>
      )}

      <ErrorBanner error={error} />
      {loading && !data && <Loading label="Buscando SDK y calculando tamaños…" />}

      <div className="tool-grid">
        {(data ?? []).map((t) => (
          <ToolCard key={t.id} tool={t} busy={busy} onRun={run} onAsk={setPending} />
        ))}
      </div>

      <ConfirmDialog
        open={pending !== null}
        title={pending?.action === "wipe" ? `¿Borrar los datos de ${pending.version.label}?` : `¿Eliminar ${pending?.version.label} ${pending?.version.version}?`}
        confirmLabel={pending?.action === "wipe" ? "Borrar datos" : "Eliminar"}
        danger
        onConfirm={() => {
          const p = pending;
          setPending(null);
          if (p) void run(p.tool, p.action, p.version.id, `${p.version.label}`);
        }}
        onCancel={() => setPending(null)}
      >
        <p className="mono small">{pending?.version.path}</p>
        {pending?.action === "wipe" ? (
          <p>El emulador vuelve al estado de fábrica (se pierden apps instaladas, cuentas y snapshots). La imagen del sistema no se toca.</p>
        ) : pending?.version.sizeBytes ? (
          <p>Se liberarán {formatBytes(pending.version.sizeBytes)}.</p>
        ) : null}
        {pending?.tool.id === "php" && <p className="muted">Se desinstalarán todos los paquetes php{pending.version.version}-* (pide contraseña).</p>}
        {pending?.tool.id === "dotnet" && <p className="muted">También se quitan sus runtimes, plantillas y paquetes si ningún otro SDK los usa.</p>}
        {pending?.action === "uninstall" && !pending.version.outdated && pending.version.extra.some((e) => e.includes("configuración global")) && (
          <p className="muted">También se quita de tu configuración global (~/.config/mise/config.toml).</p>
        )}
      </ConfirmDialog>

      <ConfirmDialog open={askShell} title="Activar la integración con la shell" confirmLabel="Activar" onConfirm={() => void enableShell()} onCancel={() => setAskShell(false)}>
        <p>Se añadirá este bloque al final de {shell?.rcFiles.join(" y ") || "~/.bashrc"} (se guarda antes una copia *.admin-tasks.bak):</p>
        <pre className="log-box small-box">{`# >>> admin-tasks >>>\n[ -f "$HOME/.config/admin-tasks/env.sh" ] && . "$HOME/.config/admin-tasks/env.sh"\n# <<< admin-tasks <<<`}</pre>
        <p className="muted small">
          Como va al final, prevalece sobre tu «export JAVA_HOME=…» actual: no hace falta que lo borres. También se crea ~/.config/environment.d/90-admin-tasks.conf para las apps gráficas
          (IntelliJ, Android Studio).
        </p>
      </ConfirmDialog>

      <Modal open={output !== null} title={output?.title ?? ""} onClose={() => setOutput(null)} size="lg">
        <pre className="log-box small-box">{output?.text}</pre>
      </Modal>
    </section>
  );
}

function ToolCard({
  tool: t,
  busy,
  onRun,
  onAsk,
}: {
  tool: ToolchainInfo;
  busy: string | null;
  onRun: (t: ToolchainInfo, a: ToolAction, target: string, label: string) => Promise<void>;
  onAsk: (p: Pending) => void;
}) {
  const [installing, setInstalling] = useState("");
  const total = t.versions.reduce((a, v) => a + (v.sizeBytes ?? 0), 0);
  const isBusy = (target: string, action: ToolAction) => busy === `${t.id}:${target}:${action}`;
  const anyBusy = busy?.startsWith(`${t.id}:`) ?? false;

  return (
    <article className="tool-card">
      <header>
        <div>
          <h3>{t.name}</h3>
          <span className="muted small">
            {t.manager}
            {total > 0 && ` · ${formatBytes(total)}`}
          </span>
        </div>
        <div className="btn-group">
          {t.outdatedCount > 0 && (
            <button
              className="btn btn-small"
              disabled={anyBusy}
              title="Borra los parches antiguos que dejó «Actualizar» (ya tienes versiones más nuevas de esas series)"
              onClick={() => void onRun(t, "prune", "", `${t.name}: quitar versiones antiguas`)}
            >
              {isBusy("", "prune") ? <Loader2 size={13} className="spin" /> : <Trash2 size={13} />} Quitar antiguas ({t.outdatedCount})
            </button>
          )}
          {t.canUpdate && (
            <button className="btn btn-small" disabled={anyBusy} onClick={() => void onRun(t, "update", "", `${t.name}: actualizar`)} title="Actualiza cada versión a su último parche (24.x → 24.y)">
              {isBusy("", "update") ? <Loader2 size={13} className="spin" /> : <RefreshCw size={13} />} Actualizar
            </button>
          )}
        </div>
      </header>

      <ul className="version-list">
        {t.versions.map((v) => (
          <li key={v.id} className={v.isCurrent ? "is-current" : v.outdated ? "is-outdated" : undefined}>
            <div className="version-main">
              <strong>{v.label}</strong>
              <span className="mono small muted">{v.version}</span>
              {v.isLts && <span className="tag">LTS</span>}
              {v.isCurrent && <span className="pill pill-ok">Activa</span>}
              {v.outdated && <span className="tag tag-warn">Versión anterior</span>}
              {v.eol && <span className={`tag ${v.eol.startsWith("sin soporte") ? "tag-bad" : ""}`}>{v.eol}</span>}
            </div>
            <div className="version-meta muted small" title={v.path}>
              {v.extra.join(" · ") || shortPath(v.path)}
            </div>
            <div className="version-actions">
              {v.sizeBytes !== null && v.sizeBytes > 0 && <span className="muted small">{formatBytes(v.sizeBytes)}</span>}
              {t.canSwitch && !v.isCurrent && !v.outdated && (
                <button className="btn btn-small" disabled={anyBusy} onClick={() => void onRun(t, "use", v.id, `${t.name} ${v.version}`)} title={t.switchNeedsRoot ? "Pide contraseña" : undefined}>
                  {isBusy(v.id, "use") ? <Loader2 size={13} className="spin" /> : <Check size={13} />} Usar
                </button>
              )}
              {v.canWipe && (
                <button className="btn btn-small" disabled={anyBusy} onClick={() => onAsk({ tool: t, action: "wipe", version: v })} title="Wipe Data: vuelve al estado de fábrica">
                  {isBusy(v.id, "wipe") ? <Loader2 size={13} className="spin" /> : <Eraser size={13} />} Borrar datos
                </button>
              )}
              {v.removable && !v.isCurrent && (
                <button className="icon-btn" disabled={anyBusy} title="Eliminar esta versión" aria-label="Eliminar esta versión" onClick={() => onAsk({ tool: t, action: "uninstall", version: v })}>
                  {isBusy(v.id, "uninstall") ? <Loader2 size={14} className="spin" /> : <Trash2 size={14} />}
                </button>
              )}
            </div>
          </li>
        ))}
      </ul>

      {t.canInstall && (
        <div className="install-box">
          <label className="small" htmlFor={`install-${t.id}`}>
            Instalar otra versión <span className="muted">· se añade a tu configuración global sin cambiar la activa</span>
          </label>
          {freeSuggestions(t).length > 0 && (
            <div className="chip-row">
              {freeSuggestions(t).map((s) => (
                <button key={s} type="button" className="chip" disabled={anyBusy} onClick={() => setInstalling(s)}>
                  {s}
                </button>
              ))}
            </div>
          )}
        <form
          className="inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (installing.trim()) void onRun(t, "install", installing.trim(), `Instalar ${t.name} ${installing.trim()}`).then(() => setInstalling(""));
          }}
        >
          <input id={`install-${t.id}`} className="input" value={installing} onChange={(e) => setInstalling(e.target.value)} placeholder={t.installPlaceholder ?? "versión"} list={`sugg-${t.id}`} disabled={anyBusy} />
          <datalist id={`sugg-${t.id}`}>
            {t.installSuggestions.map((s) => (
              <option key={s} value={s} />
            ))}
          </datalist>
          <button className="btn btn-small" disabled={anyBusy || !installing.trim()}>
            {busy?.startsWith(`${t.id}:`) && busy.endsWith(":install") ? <Loader2 size={13} className="spin" /> : <Download size={13} />} Instalar
          </button>
        </form>
        </div>
      )}

      {(t.notes.length > 0 || t.switchNeedsNewShell) && (
        <ul className="tool-notes">
          {t.switchNeedsNewShell && <li>El cambio se aplica en terminales nuevas.</li>}
          {t.notes.map((n) => (
            <li key={n}>{n}</li>
          ))}
        </ul>
      )}
    </article>
  );
}

/** Ruta con la carpeta personal abreviada (~/…). */
function shortPath(p: string): string {
  return p.replace(/^\/home\/[^/]+/, "~");
}

/** Sugerencias de instalación que aún no están en la configuración. */
function freeSuggestions(t: ToolchainInfo): string[] {
  const have = new Set(t.versions.map((v) => v.id));
  return t.installSuggestions.filter((s) => !have.has(s)).slice(0, 4);
}
