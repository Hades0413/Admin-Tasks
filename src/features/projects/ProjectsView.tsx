import { Download, FolderGit2, GitBranch, Loader2, ScanSearch, Settings2, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";

import { api, errorMessage, type ProjectInfo } from "../../api";
import { EmptyState, ErrorBanner, PageHeader, SearchInput } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { useToast } from "../../components/Toast";
import { formatBytes, formatDateTime } from "../../lib/format";

const DAY = 86_400;
type Filter = "all" | "artifacts" | "missing" | "changes";

/** Proyectos: git, versiones que pide cada uno y artefactos regenerables. El análisis es bajo demanda (calcula tamaños). */
export function ProjectsView({ onOpenSettings }: { active: boolean; onOpenSettings: () => void }) {
  const toast = useToast();
  const [projects, setProjects] = useState<ProjectInfo[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [cleaning, setCleaning] = useState<{ project: ProjectInfo; names: string[] } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [output, setOutput] = useState<{ title: string; text: string } | null>(null);

  const scan = async () => {
    setScanning(true);
    setError(null);
    try {
      setProjects(await api.projects.list());
    } catch (err) {
      setError(err);
    } finally {
      setScanning(false);
    }
  };

  const now = Date.now() / 1000;
  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (projects ?? []).filter((p) => {
      if (q && !p.name.toLowerCase().includes(q) && !p.path.toLowerCase().includes(q)) return false;
      if (filter === "artifacts") return p.artifacts.length > 0;
      if (filter === "missing") return p.requirements.some((r) => r.installed === false);
      if (filter === "changes") return (p.git?.changedFiles ?? 0) > 0 || (p.git?.ahead ?? 0) > 0;
      return true;
    });
  }, [projects, query, filter]);

  const totalArtifacts = (projects ?? []).reduce((a, p) => a + p.artifacts.reduce((b, x) => b + x.sizeBytes, 0), 0);
  const staleArtifacts = (projects ?? [])
    .filter((p) => p.lastActivity !== null && now - p.lastActivity > 90 * DAY)
    .reduce((a, p) => a + p.artifacts.reduce((b, x) => b + x.sizeBytes, 0), 0);

  const clean = async () => {
    const c = cleaning;
    if (!c) return;
    setCleaning(null);
    setBusy(c.project.path);
    try {
      const reports = await api.projects.clean(c.project.path, c.names);
      const freed = reports.reduce((a, r) => a + r.freedBytes, 0);
      const failed = reports.filter((r) => !r.ok);
      if (failed.length) toast.push("error", `${c.project.name}: no se pudo limpiar todo`, failed.map((f) => f.message).join(" · "));
      else toast.push("success", `${c.project.name} limpio`, `${formatBytes(freed)} liberados`);
      setProjects((list) => list?.map((p) => (p.path === c.project.path ? { ...p, artifacts: p.artifacts.filter((a) => !c.names.includes(a.name) || failed.some((f) => f.task === `clean:${a.name}`)) } : p)) ?? null);
    } catch (err) {
      toast.push("error", "No se pudo limpiar", errorMessage(err));
    } finally {
      setBusy(null);
    }
  };

  const installVersions = async (p: ProjectInfo) => {
    setBusy(p.path);
    try {
      const r = await api.projects.installVersions(p.path);
      toast.push(r.ok ? "success" : "error", `${p.name}: ${r.message}`);
      if (!r.ok && r.output) setOutput({ title: p.name, text: r.output });
      if (r.ok) await scan();
    } catch (err) {
      toast.push("error", "No se pudieron instalar las versiones", errorMessage(err));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="view">
      <PageHeader title="Proyectos" subtitle="Tus repositorios: cambios sin guardar, versiones que piden y espacio que puedes liberar">
        <button className="btn" onClick={onOpenSettings}>
          <Settings2 size={15} /> Carpetas
        </button>
        <button className="btn btn-primary" onClick={() => void scan()} disabled={scanning}>
          {scanning ? <Loader2 size={15} className="spin" /> : <ScanSearch size={15} />} {projects ? "Volver a analizar" : "Analizar proyectos"}
        </button>
      </PageHeader>

      <ErrorBanner error={error} />

      {!projects && !scanning && (
        <EmptyState icon={<FolderGit2 size={28} />} title="Analiza tus proyectos">
          <p>Busca repositorios en las carpetas configuradas en Ajustes (por defecto ~/Proyectos, ~/projects, ~/dev…). Calcular el tamaño de las dependencias puede tardar en discos mecánicos.</p>
        </EmptyState>
      )}
      {scanning && !projects && (
        <EmptyState icon={<Loader2 size={28} className="spin" />} title="Analizando proyectos…">
          <p>Calculando el tamaño de node_modules, target, .venv… puede tardar un minuto.</p>
        </EmptyState>
      )}

      {projects && (
        <>
          <div className="stats">
            <div className="stat">
              <span className="muted small">Proyectos</span>
              <strong className="big-number">{projects.length}</strong>
            </div>
            <div className="stat">
              <span className="muted small">Dependencias regenerables</span>
              <strong className="big-number">{formatBytes(totalArtifacts)}</strong>
            </div>
            <div className="stat">
              <span className="muted small">En proyectos sin tocar desde hace 3 meses</span>
              <strong className="big-number">{formatBytes(staleArtifacts)}</strong>
            </div>
          </div>

          <div className="toolbar">
            <SearchInput value={query} onChange={setQuery} placeholder="Buscar proyecto…" />
            <div className="chips">
              {(
                [
                  ["all", "Todos"],
                  ["artifacts", "Con dependencias"],
                  ["missing", "Versión no instalada"],
                  ["changes", "Cambios sin subir"],
                ] as [Filter, string][]
              ).map(([id, label]) => (
                <button key={id} className={`chip ${filter === id ? "is-active" : ""}`} onClick={() => setFilter(id)}>
                  {label}
                </button>
              ))}
            </div>
          </div>

          {visible.length === 0 ? (
            <EmptyState icon={<FolderGit2 size={28} />} title={projects.length ? "Ningún proyecto coincide" : "No se encontraron proyectos"}>
              {!projects.length && <p>Añade tus carpetas de proyectos en Ajustes.</p>}
            </EmptyState>
          ) : (
            <div className="tool-grid">
              {visible.map((p) => (
                <ProjectCard
                  key={p.path}
                  project={p}
                  now={now}
                  busy={busy === p.path}
                  onClean={(names) => setCleaning({ project: p, names })}
                  onInstall={() => void installVersions(p)}
                />
              ))}
            </div>
          )}
        </>
      )}

      <ConfirmDialog open={cleaning !== null} title={`¿Limpiar ${cleaning?.project.name}?`} confirmLabel="Eliminar" danger onConfirm={() => void clean()} onCancel={() => setCleaning(null)}>
        <p>Se eliminarán estas carpetas de dependencias y compilación:</p>
        <ul>
          {cleaning?.project.artifacts
            .filter((a) => cleaning.names.includes(a.name))
            .map((a) => (
              <li key={a.name}>
                <span className="mono">{a.name}</span> · {formatBytes(a.sizeBytes)}
              </li>
            ))}
        </ul>
        <p className="muted small">Se regeneran al volver a instalar o compilar el proyecto (npm install, cargo build, pip install…). Tu código no se toca.</p>
      </ConfirmDialog>

      <Modal open={output !== null} title={output?.title ?? ""} onClose={() => setOutput(null)} size="lg">
        <pre className="log-box small-box">{output?.text}</pre>
      </Modal>
    </section>
  );
}

function ProjectCard({ project: p, now, busy, onClean, onInstall }: { project: ProjectInfo; now: number; busy: boolean; onClean: (names: string[]) => void; onInstall: () => void }) {
  const size = p.artifacts.reduce((a, x) => a + x.sizeBytes, 0);
  const missing = p.requirements.filter((r) => r.installed === false);
  const idleDays = p.lastActivity ? Math.floor((now - p.lastActivity) / DAY) : null;

  return (
    <article className="tool-card">
      <header>
        <div>
          <h3>{p.name}</h3>
          <span className="muted small ellipsis" title={p.path}>
            {p.path}
          </span>
        </div>
        {p.git && (
          <span className="tag" title="Rama actual">
            <GitBranch size={11} /> {p.git.branch}
          </span>
        )}
      </header>

      <div className="service-meta">
        {p.git && p.git.changedFiles > 0 && <span className="pill pill-warn">{p.git.changedFiles} cambios sin confirmar</span>}
        {p.git && p.git.ahead > 0 && <span className="pill pill-warn">{p.git.ahead} commits sin subir</span>}
        {p.git && p.git.behind > 0 && <span className="pill pill-muted">{p.git.behind} por bajar</span>}
        {!p.git && <span className="pill pill-muted">Sin git</span>}
        {p.git?.broken && (
          <span
            className="pill pill-bad"
            title={`${p.git.broken}\n\nSi el último commit está en GitHub: haz copia de .git, borra los objetos vacíos (find .git/objects -type f -empty -delete) y ejecuta git fetch.`}
          >
            Repositorio dañado
          </span>
        )}
        {p.lastActivity && (
          <span className="muted small" title={formatDateTime(p.lastActivity * 1000)}>
            {idleDays === 0 ? "Activo hoy" : `Última actividad hace ${idleDays} días`}
          </span>
        )}
      </div>

      {p.requirements.length > 0 && (
        <ul className="version-list">
          {p.requirements.map((r) => (
            <li key={r.tool}>
              <div className="version-main">
                <strong>{r.tool}</strong>
                <span className="mono small">{r.requested}</span>
                {r.installed === true && <span className="pill pill-ok">Instalada</span>}
                {r.installed === false && <span className="pill pill-bad">No instalada</span>}
                {r.installed === null && <span className="pill pill-muted" title="Rango o alias: no se puede comprobar">?</span>}
              </div>
              <div className="muted small">{r.source}</div>
            </li>
          ))}
        </ul>
      )}

      <div className="btn-group">
        {missing.length > 0 && (
          <button className="btn btn-small" disabled={busy} onClick={onInstall} title="Instala las versiones que pide el proyecto (mise o nvm)">
            {busy ? <Loader2 size={13} className="spin" /> : <Download size={13} />} Instalar versiones
          </button>
        )}
        {p.artifacts.length > 0 && (
          <button className="btn btn-small btn-danger-ghost" disabled={busy} onClick={() => onClean(p.artifacts.map((a) => a.name))} title={p.artifacts.map((a) => `${a.name}: ${formatBytes(a.sizeBytes)}`).join("\n")}>
            {busy ? <Loader2 size={13} className="spin" /> : <Trash2 size={13} />} Limpiar {formatBytes(size)}
          </button>
        )}
      </div>
    </article>
  );
}
