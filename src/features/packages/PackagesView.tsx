import { CheckCircle2, FileBox, Fingerprint, FolderSearch, Loader2, Package, RefreshCw, ShieldAlert, Trash2 } from "lucide-react";
import { useState } from "react";

import { api, ApiError, errorMessage, type Installable, type InstalledAppImage } from "../../api";
import { EmptyState, ErrorBanner, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { Switch } from "../../components/Switch";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";
import { RecommendedTools } from "./RecommendedTools";

/** Instalar .deb y AppImage descargados a mano, de forma profesional y verificada. */
export function PackagesView({ active }: { active: boolean }) {
  const toast = useToast();
  const [extraDir, setExtraDir] = useState("");
  const fetchList = () => api.packages.list(extraDir.trim() || null);
  const { data: files, error, loading, refresh } = usePolling(fetchList, null, active);
  const { data: appimages, refresh: refreshAppImages } = usePolling(api.packages.appimages, null, active);
  const [target, setTarget] = useState<Installable | null>(null);
  const [removing, setRemoving] = useState<InstalledAppImage | null>(null);
  const [output, setOutput] = useState<{ title: string; text: string } | null>(null);

  const remove = async () => {
    const a = removing;
    if (!a) return;
    setRemoving(null);
    try {
      const r = await api.packages.removeAppImage(a.name);
      toast.push("success", r.message, `${formatBytes(r.freedBytes)} liberados`);
      await refreshAppImages();
    } catch (err) {
      toast.push("error", "No se pudo desinstalar", errorMessage(err));
    }
  };

  return (
    <section className="view">
      <PageHeader title="Instalar apps" subtitle="Herramientas recomendadas y programas .deb o AppImage descargados de su web oficial">
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>

      <RecommendedTools active={active} />

      <div className="card">
        <p className="muted small">
          Antes de instalar algo descargado, comprueba si existe en Flatpak (Flathub) o en apt: se actualiza solo. Usa .deb o AppImage solo cuando el fabricante no publique otra cosa, y descárgalo siempre de su web oficial.
        </p>
        <div className="inline-form">
          <FolderSearch size={16} />
          <input className="input" value={extraDir} placeholder="Otra carpeta además de Descargas (opcional), p. ej. /home/tu/Escritorio" onChange={(e) => setExtraDir(e.target.value)} onKeyDown={(e) => e.key === "Enter" && void refresh()} />
          <button className="btn" onClick={() => void refresh()}>
            Buscar
          </button>
        </div>
      </div>

      <ErrorBanner error={error} />
      <h2 className="section-title">Archivos encontrados</h2>
      {files && files.length === 0 && (
        <EmptyState icon={<FileBox size={28} />} title="No hay .deb ni AppImage en Descargas">
          <p>Descarga el paquete desde la web oficial del fabricante y pulsa «Actualizar».</p>
        </EmptyState>
      )}
      <div className="tool-grid">
        {(files ?? []).map((f) => (
          <article key={f.path} className="tool-card">
            <header>
              <div>
                <h3>{f.name}</h3>
                <span className="muted small ellipsis" title={f.path}>
                  {f.fileName} · {formatBytes(f.sizeBytes)}
                </span>
              </div>
              <span className="tag">{f.kind === "deb" ? ".deb" : "AppImage"}</span>
            </header>
            {f.description && <p className="service-desc">{f.description}</p>}
            <div className="service-meta">
              {f.version && <span className="muted small">Versión {f.version}</span>}
              {f.maintainer && <span className="muted small">· {f.maintainer}</span>}
              {f.kind === "deb" && !f.archOk && <span className="pill pill-bad">Arquitectura {f.architecture}: no compatible</span>}
            </div>
            <div className="btn-group">
              <button className="btn btn-small btn-primary" disabled={!f.archOk} onClick={() => setTarget(f)}>
                <Package size={13} /> Instalar…
              </button>
            </div>
          </article>
        ))}
      </div>

      <h2 className="section-title">AppImage instaladas</h2>
      <p className="muted small">
        En <span className="mono">~/Applications/&lt;App&gt;/</span>, con su icono y lanzador en el menú de aplicaciones.
      </p>
      {appimages && appimages.length === 0 && <p className="muted">Ninguna todavía.</p>}
      <ul className="version-list">
        {(appimages ?? []).map((a) => (
          <li key={a.dir}>
            <div className="version-main">
              <strong>{a.name}</strong>
              <span className="mono small">{formatBytes(a.sizeBytes)}</span>
              {!a.hasLauncher && <span className="pill pill-warn">Sin lanzador</span>}
            </div>
            <div className="muted small">{a.dir}</div>
            <div className="version-actions">
              <button className="icon-btn" title={`Desinstalar ${a.name}`} aria-label={`Desinstalar ${a.name}`} onClick={() => setRemoving(a)}>
                <Trash2 size={14} />
              </button>
            </div>
          </li>
        ))}
      </ul>

      {target && (
        <InstallDialog
          item={target}
          onClose={() => setTarget(null)}
          onDone={(ok, msg, out) => {
            toast.push(ok ? "success" : "error", msg);
            if (!ok && out) setOutput({ title: target.name, text: out });
            setTarget(null);
            void refreshAppImages();
          }}
        />
      )}

      <ConfirmDialog open={removing !== null} title={`¿Desinstalar ${removing?.name}?`} confirmLabel="Desinstalar" danger onConfirm={() => void remove()} onCancel={() => setRemoving(null)}>
        <p>Se borra su carpeta en ~/Applications, el icono y el lanzador. Sus datos de usuario (en ~/.config) no se tocan.</p>
      </ConfirmDialog>

      <Modal open={output !== null} title={output?.title ?? ""} onClose={() => setOutput(null)} size="lg">
        <pre className="log-box small-box">{output?.text}</pre>
      </Modal>
    </section>
  );
}

function InstallDialog({ item, onClose, onDone }: { item: Installable; onClose: () => void; onDone: (ok: boolean, msg: string, output?: string) => void }) {
  const toast = useToast();
  const [expected, setExpected] = useState("");
  const [actual, setActual] = useState<string | null>(null);
  const [computing, setComputing] = useState(false);
  const [noSandbox, setNoSandbox] = useState(false);
  const [installing, setInstalling] = useState(false);
  const want = expected.trim().toLowerCase();
  const matches = actual !== null && want.length === 64 ? actual === want : null;

  const compute = async () => {
    setComputing(true);
    try {
      setActual(await api.packages.sha256(item.path));
    } catch (err) {
      toast.push("error", "No se pudo calcular", errorMessage(err));
    } finally {
      setComputing(false);
    }
  };

  const install = async () => {
    setInstalling(true);
    try {
      const sha = want || null;
      const r = item.kind === "deb" ? await api.packages.installDeb(item.path, sha) : await api.packages.installAppImage(item.path, sha, noSandbox);
      onDone(r.ok, r.message, r.output);
    } catch (err) {
      const rejected = err instanceof ApiError && err.kind === "authRejected";
      onDone(false, rejected ? "Cancelado" : errorMessage(err));
    } finally {
      setInstalling(false);
    }
  };

  return (
    <Modal
      open
      title={`Instalar ${item.name}`}
      onClose={onClose}
      footer={
        <button className="btn btn-primary" disabled={installing || matches === false} onClick={() => void install()}>
          {installing ? <Loader2 size={14} className="spin" /> : <Package size={14} />} Instalar
        </button>
      }
    >
      <p className="muted small">{item.kind === "deb" ? "Se instala con apt (resuelve dependencias). Antes se simula y se cancela si fuera a eliminar algún paquete. Pide tu contraseña." : `Se copia a ~/Applications/ con su icono y lanzador. Su contenido se lee sin ejecutarla.`}</p>

      <div className="field">
        <span>
          <Fingerprint size={13} /> SHA-256 publicado por el fabricante (recomendado)
        </span>
        <input className="input mono" value={expected} placeholder="Pega aquí el checksum de la web de descarga" onChange={(e) => setExpected(e.target.value)} />
        <div className="inline-form">
          <button className="btn btn-small" disabled={computing} onClick={() => void compute()}>
            {computing ? <Loader2 size={13} className="spin" /> : <Fingerprint size={13} />} Calcular el del archivo
          </button>
          {matches === true && (
            <span className="ok-text small">
              <CheckCircle2 size={13} /> Coincide: el archivo es el original
            </span>
          )}
          {matches === false && (
            <span className="warn-text small">
              <ShieldAlert size={13} /> No coincide: no lo instales
            </span>
          )}
        </div>
        {actual && <span className="mono small muted">{actual}</span>}
      </div>

      {item.kind === "appimage" && (
        <div className="field">
          <Switch checked={noSandbox} onChange={setNoSandbox} label="Modo compatibilidad (--no-sandbox)" />
          <span className="muted small">Solo si la app no abre: algunas apps Electron lo necesitan en Ubuntu 24.04. Desactiva una protección de la app, así que úsalo únicamente con apps de confianza.</span>
        </div>
      )}
    </Modal>
  );
}
