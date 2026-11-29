import { Plus, Save, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";

import { api, errorMessage, type Settings } from "../../api";
import { ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { Switch } from "../../components/Switch";
import { getThemePref, setThemePref, type ThemePref } from "../../lib/prefs";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

type FileKind = "catalog" | "profiles" | "apps";

const FILE_TEMPLATES: Record<FileKind, string> = {
  apps: `# Añade o sustituye apps del catálogo de Modos (se combinan por id).
# category: "game" (la cierra el Modo desarrollo), "dev" (la cierra el Modo juego)
# o "general" (ningún modo la cierra por categoría).
[[app]]
id = "mi-juego"
name = "Mi juego"
category = "game"
desktop = ["com.ejemplo.MiJuego"]   # id del lanzador sin .desktop; admite «*» al final
processes = ["mijuego"]             # nombre del proceso, por si se abre desde la terminal
`,
  catalog: `# Añade o sustituye servicios de «Servicios de desarrollo» (se combinan por id).
[[service]]
id = "rabbitmq"
name = "RabbitMQ"
category = "Mensajería"
units = ["rabbitmq-server.service"]
ports = [5672, 15672]
description = "Broker AMQP"
`,
  profiles: `# Perfiles de entorno (se combinan con los predeterminados por id).
[[profile]]
id = "mi-proyecto"
name = "Mi proyecto"
description = "Arranca Docker y el compose de mi proyecto"
start_services = ["docker"]
start_compose = ["mi-proyecto"]
`,
};

export function SettingsView() {
  const toast = useToast();
  const { data, error, loading, mutate } = usePolling(api.settings.get, null);
  const { data: paths } = usePolling(api.security.config, null);
  const [draft, setDraft] = useState<Settings | null>(null);
  const [newRoot, setNewRoot] = useState("");
  const [newProjectRoot, setNewProjectRoot] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (data && !draft) setDraft(data);
  }, [data, draft]);

  if (loading && !data) return <Loading />;
  if (!draft) return <ErrorBanner error={error} />;

  const dirty = JSON.stringify(draft) !== JSON.stringify(data);
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setDraft({ ...draft, [k]: v });
  const setAlert = <K extends keyof Settings["alerts"]>(k: K, v: Settings["alerts"][K]) => setDraft({ ...draft, alerts: { ...draft.alerts, [k]: v } });

  const save = async () => {
    setSaving(true);
    try {
      const saved = await api.settings.save(draft);
      mutate(() => saved);
      setDraft(saved);
      toast.push("success", "Ajustes guardados");
    } catch (err) {
      toast.push("error", "No se pudieron guardar", errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const addProjectRoot = () => {
    const r = newProjectRoot.trim();
    if (!r || !(r.startsWith("/") || r.startsWith("~")) || draft.project_roots.includes(r)) return;
    set("project_roots", [...draft.project_roots, r]);
    setNewProjectRoot("");
  };

  const addRoot = () => {
    const r = newRoot.trim();
    if (!r || !(r.startsWith("/") || r.startsWith("~")) || draft.scan_roots.includes(r)) return;
    set("scan_roots", [...draft.scan_roots, r]);
    setNewRoot("");
  };

  return (
    <section className="view settings">
      <PageHeader title="Ajustes" subtitle={paths?.configDir ? `Se guardan en ${paths.configDir}` : undefined}>
        <button className="btn btn-primary" disabled={!dirty || saving} onClick={() => void save()}>
          <Save size={15} /> {saving ? "Guardando…" : "Guardar cambios"}
        </button>
      </PageHeader>

      <div className="settings-grid">
        <AppearanceCard />

        <div className="card">
          <h2>General</h2>
          <AutostartSwitch />
          <Switch checked={draft.close_to_tray} onChange={(v) => set("close_to_tray", v)} label="Al cerrar la ventana, seguir en la bandeja del sistema" />
          <NumberField label="Días de historial de rendimiento" value={draft.history_days} min={1} max={365} onChange={(v) => set("history_days", v)} />
        </div>

        <div className="card">
          <h2>Alertas</h2>
          <Switch checked={draft.alerts.enabled} onChange={(v) => setAlert("enabled", v)} label="Notificaciones de escritorio" />
          <fieldset disabled={!draft.alerts.enabled} className="fields">
            <NumberField label="CPU por encima de (%)" value={draft.alerts.cpu_percent} min={10} max={100} onChange={(v) => setAlert("cpu_percent", v)} />
            <NumberField label="…durante (segundos)" value={draft.alerts.cpu_seconds} min={10} max={3600} onChange={(v) => setAlert("cpu_seconds", v)} />
            <NumberField label="Memoria por encima de (%)" value={draft.alerts.memory_percent} min={10} max={100} onChange={(v) => setAlert("memory_percent", v)} />
            <NumberField label="Disco con menos de (% libre)" value={draft.alerts.disk_free_percent} min={1} max={50} onChange={(v) => setAlert("disk_free_percent", v)} />
            <NumberField label="Temperatura de GPU (°C)" value={draft.alerts.gpu_temperature_c} min={50} max={110} onChange={(v) => setAlert("gpu_temperature_c", v)} />
            <Switch checked={draft.alerts.failed_services} onChange={(v) => setAlert("failed_services", v)} label="Avisar si un servicio falla" />
            <Switch checked={draft.alerts.new_exposed_ports} onChange={(v) => setAlert("new_exposed_ports", v)} label="Avisar si se abre un puerto nuevo a la red" />
            <Switch checked={draft.alerts.disk_errors} onChange={(v) => setAlert("disk_errors", v)} label="Avisar si un disco tiene errores de lectura" />
            <Switch checked={draft.alerts.check_updates} onChange={(v) => setAlert("check_updates", v)} label="Comprobar actualizaciones cada 6 h y avisar si hay de seguridad" />
            <Switch checked={draft.alerts.stale_backup} onChange={(v) => setAlert("stale_backup", v)} label="Avisar si la copia de seguridad falla o tiene más de 7 días" />
          </fieldset>
          <p className="muted small">Las notificaciones tienen un botón «Ver en Admin Tasks» que abre la pestaña donde se resuelve el aviso.</p>
        </div>

        <ConfigTransferCard onImported={(s) => { mutate(() => s); setDraft(s); }} />

        <div className="card">
          <h2>Auditoría</h2>
          <p className="muted small">Carpetas donde buscar archivos .env con permisos laxos (~ = tu carpeta personal).</p>
          <ul className="root-list">
            {draft.scan_roots.map((r) => (
              <li key={r}>
                <code>{r}</code>
                <button className="icon-btn" onClick={() => set("scan_roots", draft.scan_roots.filter((x) => x !== r))} aria-label={`Quitar ${r}`}>
                  <Trash2 size={14} />
                </button>
              </li>
            ))}
          </ul>
          <div className="inline-form">
            <input className="input" value={newRoot} onChange={(e) => setNewRoot(e.target.value)} placeholder="/ruta/a/proyectos" onKeyDown={(e) => e.key === "Enter" && addRoot()} />
            <button className="btn" onClick={addRoot}>
              <Plus size={15} /> Añadir
            </button>
          </div>
          <NumberField label="Profundidad máxima" value={draft.max_scan_depth} min={1} max={12} onChange={(v) => set("max_scan_depth", v)} />
        </div>

        <div className="card">
          <h2>Proyectos</h2>
          <p className="muted small">Carpetas donde buscar tus repositorios para la pestaña Proyectos (~ = tu carpeta personal). Las que no existan se ignoran.</p>
          <ul className="root-list">
            {draft.project_roots.map((r) => (
              <li key={r}>
                <code>{r}</code>
                <button className="icon-btn" onClick={() => set("project_roots", draft.project_roots.filter((x) => x !== r))} aria-label={`Quitar ${r}`}>
                  <Trash2 size={14} />
                </button>
              </li>
            ))}
          </ul>
          <div className="inline-form">
            <input className="input" value={newProjectRoot} onChange={(e) => setNewProjectRoot(e.target.value)} placeholder="/media/disco/proyectos" onKeyDown={(e) => e.key === "Enter" && addProjectRoot()} />
            <button className="btn" onClick={addProjectRoot}>
              <Plus size={15} /> Añadir
            </button>
          </div>
          <NumberField label="Profundidad de búsqueda" value={draft.project_scan_depth} min={1} max={8} onChange={(v) => set("project_scan_depth", v)} />
        </div>
      </div>

      <ConfigEditor kind="profiles" title="Perfiles de entorno" />
      <ConfigEditor kind="catalog" title="Catálogo de servicios de desarrollo" />
      <ConfigEditor kind="apps" title="Catálogo de aplicaciones (Modos)" />
    </section>
  );
}

function NumberField({ label, value, min, max, onChange }: { label: string; value: number; min: number; max: number; onChange: (v: number) => void }) {
  return (
    <label className="field">
      <span>{label}</span>
      <input
        className="input input-num"
        type="number"
        value={value}
        min={min}
        max={max}
        onChange={(e) => {
          const n = Number(e.target.value);
          if (Number.isFinite(n)) onChange(Math.min(max, Math.max(min, n)));
        }}
      />
    </label>
  );
}

/** Editor de TOML con validación en el backend antes de guardar. */
function ConfigEditor({ kind, title }: { kind: FileKind; title: string }) {
  const toast = useToast();
  const { data, refresh } = usePolling(() => api.settings.readFile(kind), null);
  const [text, setText] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const value = text ?? (data?.exists ? data.content : FILE_TEMPLATES[kind]);

  const save = async () => {
    try {
      await api.settings.writeFile(kind, value);
      setErr(null);
      setText(null);
      await refresh();
      toast.push("success", `${title} guardado`, "Los cambios se aplican al recargar la pestaña correspondiente");
    } catch (e) {
      setErr(errorMessage(e));
    }
  };

  return (
    <div className="card">
      <div className="group-header">
        <h2>{title}</h2>
        <span className="muted small mono">{data?.path}</span>
        <div className="btn-group">
          <button className="btn btn-small btn-primary" onClick={() => void save()}>
            <Save size={13} /> Validar y guardar
          </button>
        </div>
      </div>
      {!data?.exists && <p className="muted small">El archivo aún no existe: abajo tienes una plantilla de ejemplo.</p>}
      <textarea className="code-editor" spellCheck={false} value={value} onChange={(e) => setText(e.target.value)} rows={12} />
      {err && <p className="warn-text small">{err}</p>}
    </div>
  );
}

const THEMES: { id: ThemePref; label: string; hint: string }[] = [
  { id: "system", label: "Sistema", hint: "Claro u oscuro según GNOME (Ajustes → Apariencia)" },
  { id: "gtk", label: "Mi tema del escritorio", hint: "Usa los colores de tu tema GTK activo, como el gestor de archivos" },
  { id: "light", label: "Claro", hint: "Siempre claro" },
  { id: "dark", label: "Oscuro", hint: "Siempre oscuro" },
];

function AppearanceCard() {
  const [theme, setTheme] = useState<ThemePref>(getThemePref);
  return (
    <div className="card">
      <h2>Apariencia</h2>
      <div className="segmented">
        {THEMES.map((t) => (
          <button
            key={t.id}
            className={`chip ${theme === t.id ? "is-active" : ""}`}
            title={t.hint}
            onClick={() => {
              setTheme(t.id);
              setThemePref(t.id);
            }}
          >
            {t.label}
          </button>
        ))}
      </div>
      <p className="muted small">{THEMES.find((t) => t.id === theme)?.hint}</p>
    </div>
  );
}

/** Abrir Admin Tasks al iniciar sesión (minimizada en la bandeja). */
function AutostartSwitch() {
  const toast = useToast();
  const { data: enabled, mutate } = usePolling(api.settings.appAutostart, null);
  const change = async (v: boolean) => {
    try {
      await api.settings.setAppAutostart(v);
      mutate(() => v);
      toast.push("success", v ? "Admin Tasks se abrirá al iniciar sesión (en la bandeja)" : "Ya no se abrirá al iniciar sesión");
    } catch (err) {
      toast.push("error", "No se pudo cambiar", errorMessage(err));
    }
  };
  return (
    <Switch
      checked={enabled ?? false}
      disabled={enabled === undefined}
      onChange={(v) => void change(v)}
      label="Abrir Admin Tasks al iniciar el sistema (minimizada en la bandeja, para vigilar y avisar)"
    />
  );
}

/** Exportar e importar la configuración de la app (sin claves ni contraseñas). */
function ConfigTransferCard({ onImported }: { onImported: (s: Settings) => void }) {
  const toast = useToast();
  const { data: defaultPath } = usePolling(api.appConfig.defaultPath, null);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const value = path || defaultPath || "";
  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
    } catch (err) {
      toast.push("error", "No se pudo completar", errorMessage(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="card">
      <h2>Copia de la configuración</h2>
      <p className="muted small">Guarda los ajustes, catálogos y perfiles de Admin Tasks en un archivo para llevarlos a otro equipo o recuperarlos tras formatear. No incluye claves ni contraseñas (están en el llavero).</p>
      <div className="inline-form">
        <input className="input mono" value={value} onChange={(e) => setPath(e.target.value)} />
      </div>
      <div className="btn-group">
        <button className="btn" disabled={busy || !value} onClick={() => void run(async () => toast.push("success", "Configuración exportada", await api.appConfig.exportTo(value)))}>
          Exportar
        </button>
        <button className="btn" disabled={busy || !value} onClick={() => void run(async () => {
          const s = await api.appConfig.importFrom(value);
          onImported(s);
          toast.push("success", "Configuración importada", "Se guardó una copia de la anterior (.bak)");
        })}>
          Importar
        </button>
      </div>
    </div>
  );
}
