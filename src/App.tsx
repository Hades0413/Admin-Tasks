import { Activity, AppWindow, ArchiveRestore, BookOpen, Bot, Boxes, Command, ToggleLeft, ToggleRight, Disc3, PackagePlus, Cog, Download, FolderGit2, Gamepad2, Globe, HardDrive, History, HardDriveDownload, House, KeyRound, Layers3, LayoutList, Power, ServerCog, Settings2, ShieldCheck, Sparkles, Users, type LucideIcon } from "lucide-react";
import { lazy, memo, startTransition, Suspense, useEffect, useRef, useState, type ReactNode } from "react";

import { ALERT_EVENT, api, MODE_PREVIEW_EVENT, NAVIGATE_EVENT, type Alert, type SecurityReport } from "./api";
import { Loading } from "./components/Common";
import { CommandPalette, type PaletteItem } from "./components/CommandPalette";
import { Onboarding } from "./components/Onboarding";
import { useToast } from "./components/Toast";
import { getThemePref, getUiMode, isOnboarded, setUiMode, type ThemePref, type UiMode } from "./lib/prefs";
import { applyTheme } from "./lib/theme";
import { ASK_AI_EVENT } from "./lib/askAi";
import { NAVIGATE_UI_EVENT, ViewIdContext } from "./lib/viewContext";
import { HomeView, type HomeTarget } from "./features/home/HomeView";
import { ModesView, type PreviewRequest } from "./features/modes/ModesView";
import { useDesktopAppearance } from "./hooks/useDesktopAppearance";
import { useEvent } from "./hooks/useEvent";
import { useLatestSample } from "./hooks/usePerformance";
import { usePolling } from "./hooks/usePolling";
import { formatPercent } from "./lib/format";

// Cada pestaña se descarga y evalúa al abrirla por primera vez (arranque más ligero).
const ContainersView = lazy(() => import("./features/containers/ContainersView").then((m) => ({ default: m.ContainersView })));
const AccountsView = lazy(() => import("./features/accounts/AccountsView").then((m) => ({ default: m.AccountsView })));
const ApplicationsView = lazy(() => import("./features/applications/ApplicationsView").then((m) => ({ default: m.ApplicationsView })));
const DevServicesView = lazy(() => import("./features/devservices/DevServicesView").then((m) => ({ default: m.DevServicesView })));
const MigrationView = lazy(() => import("./features/migration/MigrationView").then((m) => ({ default: m.MigrationView })));
const AiView = lazy(() => import("./features/ai/AiView").then((m) => ({ default: m.AiView })));
const DisksView = lazy(() => import("./features/disks/DisksView").then((m) => ({ default: m.DisksView })));
const PackagesView = lazy(() => import("./features/packages/PackagesView").then((m) => ({ default: m.PackagesView })));
const IdentityView = lazy(() => import("./features/identity/IdentityView").then((m) => ({ default: m.IdentityView })));
const SpaceView = lazy(() => import("./features/space/SpaceView").then((m) => ({ default: m.SpaceView })));
const UpdatesView = lazy(() => import("./features/updates/UpdatesView").then((m) => ({ default: m.UpdatesView })));
const GuideView = lazy(() => import("./features/guide/GuideView").then((m) => ({ default: m.GuideView })));
const BackupsView = lazy(() => import("./features/backups/BackupsView").then((m) => ({ default: m.BackupsView })));
const HistoryView = lazy(() => import("./features/history/HistoryView").then((m) => ({ default: m.HistoryView })));
const ProjectsView = lazy(() => import("./features/projects/ProjectsView").then((m) => ({ default: m.ProjectsView })));
const VersionsView = lazy(() => import("./features/versions/VersionsView").then((m) => ({ default: m.VersionsView })));
const MaintenanceView = lazy(() => import("./features/maintenance/MaintenanceView").then((m) => ({ default: m.MaintenanceView })));
const NetworkView = lazy(() => import("./features/network/NetworkView").then((m) => ({ default: m.NetworkView })));
const PerformanceView = lazy(() => import("./features/performance/PerformanceView").then((m) => ({ default: m.PerformanceView })));
const ProcessesView = lazy(() => import("./features/processes/ProcessesView").then((m) => ({ default: m.ProcessesView })));
const SecurityView = lazy(() => import("./features/security/SecurityView").then((m) => ({ default: m.SecurityView })));
const SystemServicesView = lazy(() => import("./features/services/SystemServicesView").then((m) => ({ default: m.SystemServicesView })));
const SettingsView = lazy(() => import("./features/settings/SettingsView").then((m) => ({ default: m.SettingsView })));
const StartupView = lazy(() => import("./features/startup/StartupView").then((m) => ({ default: m.StartupView })));

type ViewId =
  | "home"
  | "disks"
  | "packages"
  | "ai"
  | "identity"
  | "updates"
  | "space"
  | "processes"
  | "performance"
  | "network"
  | "modes"
  | "devservices"
  | "containers"
  | "versions"
  | "projects"
  | "services"
  | "applications"
  | "startup"
  | "maintenance"
  | "history"
  | "backups"
  | "security"
  | "accounts"
  | "migration"
  | "guide"
  | "settings";

interface NavItem {
  id: ViewId;
  label: string;
  icon: LucideIcon;
}

/** Menú agrupado por secciones; el orden define los atajos Ctrl+1…9/0. */
const SECTIONS: { title: string; items: NavItem[] }[] = [
  { title: "", items: [
    { id: "home", label: "Inicio", icon: House },
    { id: "ai", label: "Asistente IA", icon: Bot },
  ] },
  {
    title: "Monitor",
    items: [
      { id: "processes", label: "Procesos", icon: LayoutList },
      { id: "performance", label: "Rendimiento", icon: Activity },
      { id: "network", label: "Red", icon: Globe },
    ],
  },
  {
    title: "Desarrollo",
    items: [
      { id: "modes", label: "Modos", icon: Gamepad2 },
      { id: "devservices", label: "Servicios de desarrollo", icon: ServerCog },
      { id: "containers", label: "Contenedores", icon: Boxes },
      { id: "versions", label: "Versiones", icon: Layers3 },
      { id: "projects", label: "Proyectos", icon: FolderGit2 },
    ],
  },
  {
    title: "Sistema",
    items: [
      { id: "updates", label: "Actualizaciones", icon: Download },
      { id: "space", label: "Espacio en disco", icon: HardDrive },
      { id: "disks", label: "Discos", icon: Disc3 },
      { id: "backups", label: "Copias de seguridad", icon: ArchiveRestore },
      { id: "packages", label: "Instalar apps", icon: PackagePlus },
      { id: "applications", label: "Aplicaciones", icon: AppWindow },
      { id: "services", label: "Servicios del sistema", icon: Cog },
      { id: "startup", label: "Apps al iniciar", icon: Power },
      { id: "maintenance", label: "Mantenimiento", icon: Sparkles },
      { id: "history", label: "Historial", icon: History },
    ],
  },
  {
    title: "Seguridad",
    items: [
      { id: "security", label: "Seguridad", icon: ShieldCheck },
      { id: "identity", label: "Identidad y claves", icon: KeyRound },
      { id: "accounts", label: "Usuarios", icon: Users },
      { id: "migration", label: "Preparar formateo", icon: HardDriveDownload },
    ],
  },
  { title: "", items: [
    { id: "guide", label: "Guía", icon: BookOpen },
    { id: "settings", label: "Ajustes", icon: Settings2 },
  ] },
];

const NAV: NavItem[] = SECTIONS.flatMap((s) => s.items);

/** Pestañas del modo sencillo: lo esencial para un usuario medio. */
/** Pestañas que se mantienen cargadas además de la visible (menos memoria en WebKit). */
const KEEP_LOADED = 4;
/** Una vez abiertas, no se descargan nunca (conversación del asistente, resumen). */
const ALWAYS_LOADED = new Set<ViewId>(["home", "ai"]);

const SIMPLE_VIEWS = new Set<ViewId>(["home", "ai", "updates", "packages", "disks", "space", "modes", "backups", "history", "guide", "settings"]);

/** Sinónimos y tareas para encontrar cada pestaña desde la paleta (Ctrl+K). */
const KEYWORDS: Partial<Record<ViewId, string>> = {
  home: "resumen avisos salud estado",
  ai: "instalar ia chatgpt claude gemini ollama asistente",
  updates: "actualizar upgrade apt flatpak snap parches",
  packages: "instalar deb appimage descargar paquete",
  disks: "montar desmontar usb particion smart fstab disco",
  space: "espacio ocupa limpiar archivos grandes",
  modes: "juego gaming desarrollo modo cerrar apps",
  devservices: "mysql postgres docker apache nginx redis base de datos servicio",
  containers: "docker compose contenedor",
  versions: "node java python mise nvm version sdk",
  projects: "git repositorio node_modules limpiar proyecto",
  processes: "matar cerrar programa cpu memoria proceso",
  performance: "cpu ram gpu temperatura grafica rendimiento",
  network: "puerto red conexiones internet",
  maintenance: "limpiar cache basura reparar mantenimiento",
  history: "historial deshacer revertir cambios registro acciones",
  backups: "copia seguridad backup restic restaurar recuperar archivos versiones",
  guide: "ayuda manual guia como funciona tutorial",
  security: "auditoria firewall seguridad",
  identity: "ssh clave git firma token gh",
  startup: "inicio arranque autostart",
  settings: "ajustes configuracion preferencias",
};

/**
 * Contenedor de pestaña. Las pestañas ocultas no se vuelven a pintar aunque
 * App se actualice cada segundo con las muestras de rendimiento: así cambiar
 * de menú solo cuesta pintar la pestaña de destino.
 */
const Pane = memo(
  function Pane({ id, active, children }: { id: string; active: boolean; children: ReactNode }) {
    return (
      <div hidden={!active} className="pane">
        <ViewIdContext.Provider value={id}>
          <Suspense fallback={<Loading />}>{children}</Suspense>
        </ViewIdContext.Provider>
      </div>
    );
  },
  (prev, next) => !prev.active && !next.active,
);

/** CPU y RAM al pie del menú: lo único que se repinta con cada muestra. */
function SidebarFoot() {
  const last = useLatestSample();
  if (!last) return null;
  return (
    <div className="sidebar-foot">
      <div>
        <span className="muted small">CPU</span>
        <strong>{formatPercent(last.cpuTotal)}</strong>
      </div>
      <div>
        <span className="muted small">RAM</span>
        <strong>{formatPercent(last.memTotal ? (last.memUsed / last.memTotal) * 100 : 0)}</strong>
      </div>
    </div>
  );
}

// Cada pestaña se carga al abrirla por primera vez (antes se precargaban todas: más RAM en WebKit).

export function App() {
  const [view, setView] = useState<ViewId>("home");
  const [uiMode, setMode] = useState<UiMode>(getUiMode);
  const [paletteOpen, setPaletteOpen] = useState(false);
  // Tema: se aplica al arrancar, al cambiarlo en Ajustes y si cambias el de GNOME
  const [themePref, setThemePrefState] = useState<ThemePref>(getThemePref);
  const followsDesktop = themePref === "system" || themePref === "gtk";
  const desktop = useDesktopAppearance(followsDesktop);
  useEffect(() => applyTheme(themePref, desktop ?? null), [themePref, desktop]);
  // Si se abre una pestaña desde Inicio, la paleta o un aviso, que se vea en el menú
  useEffect(() => {
    document.querySelector(".nav .nav-item.is-active")?.scrollIntoView({ block: "nearest" });
  }, [view]);
  // Muestras cada segundo solo con gráficas en tiempo real a la vista (si no, cada 2 s).
  useEffect(() => {
    api.metrics.setLive(view === "performance" || view === "processes").catch(() => undefined);
  }, [view]);
  useEffect(() => {
    const onTheme = (e: Event) => setThemePrefState((e as CustomEvent<ThemePref>).detail);
    window.addEventListener("admin-tasks:theme", onTheme);
    return () => window.removeEventListener("admin-tasks:theme", onTheme);
  }, []);
  const [showOnboarding, setShowOnboarding] = useState(() => !isOnboarded());
  const visibleSections = SECTIONS.map((s) => ({ ...s, items: s.items.filter((i) => uiMode === "advanced" || SIMPLE_VIEWS.has(i.id)) })).filter((s) => s.items.length > 0);
  const toggleMode = () => {
    const next: UiMode = uiMode === "simple" ? "advanced" : "simple";
    setUiMode(next);
    setMode(next);
    if (next === "simple" && !SIMPLE_VIEWS.has(view)) setView("home");
  };
  // Las vistas visitadas se mantienen montadas (ocultas) para conservar su estado.
  // Pestañas cargadas: las últimas visitadas (más Inicio y el Asistente IA, que
  // guarda la conversación). El resto se descarga y se vuelve a cargar al abrirla.
  const [visited, setVisited] = useState<ViewId[]>(["home"]);
  const [securityReport, setSecurityReport] = useState<SecurityReport | null>(null);
  const { data: systemInfo } = usePolling(api.system.info, null);

  const visitedOnce = useRef(new Set<ViewId>(["home"]));
  const open = (id: ViewId) => {
    visitedOnce.current.add(id);
    // La transición mantiene la interfaz respondiendo mientras se pinta la nueva pestaña.
    startTransition(() => {
      setView(id);
      setVisited((v) => [id, ...v.filter((x) => x !== id)].slice(0, KEEP_LOADED));
    });
  };



  // Alertas del backend: además de la notificación de escritorio, un aviso en la app.
  const toast = useToast();
  useEvent<Alert>(ALERT_EVENT, (a) => toast.push("info", a.title, a.body));

  // Notificación pulsada → abrir la pestaña donde se resuelve el aviso.
  useEvent<string>(NAVIGATE_EVENT, (id) => {
    if (NAV.some((n) => n.id === id)) open(id as ViewId);
  });
  // Enlaces internos (p. ej. «Abrir la guía completa» desde la ayuda de una vista).
  useEffect(() => {
    const onNav = (e: Event) => {
      const id = (e as CustomEvent<string>).detail;
      if (NAV.some((n) => n.id === id)) open(id as ViewId);
    };
    window.addEventListener(NAVIGATE_UI_EVENT, onNav);
    return () => window.removeEventListener(NAVIGATE_UI_EVENT, onNav);
  }, []);
  // «Explicar con IA» desde otra pestaña.
  useEffect(() => {
    const onAsk = () => open("ai");
    window.addEventListener(ASK_AI_EVENT, onAsk);
    return () => window.removeEventListener(ASK_AI_EVENT, onAsk);
  }, []);

  // Bandeja → un modo que cierra apps abre aquí su vista previa para confirmarlo.
  const [previewRequest, setPreviewRequest] = useState<PreviewRequest>(null);
  const showModePreview = (id: string) => {
    open("modes");
    setPreviewRequest({ id, nonce: Date.now() });
  };
  useEvent<string>(MODE_PREVIEW_EVENT, showModePreview);
  // Si la ventana se acaba de crear (estaba liberada en la bandeja), los avisos
  // que la abrieron quedaron pendientes: se recogen al cargar.
  useEffect(() => {
    api.appWindow
      .pending()
      .then((list) => {
        for (const e of list) {
          if (e.event === MODE_PREVIEW_EVENT) showModePreview(e.payload);
          else if (e.event === NAVIGATE_EVENT && NAV.some((n) => n.id === e.payload)) open(e.payload as ViewId);
        }
      })
      .catch(() => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Atajos Ctrl+1…9 y Ctrl+0 para cambiar de pestaña.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen(true);
        return;
      }
      if (!e.ctrlKey || e.altKey || e.metaKey || !/^[0-9]$/.test(e.key)) return;
      const item = NAV[e.key === "0" ? 9 : Number(e.key) - 1];
      if (item) {
        e.preventDefault();
        open(item.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const panes: Record<ViewId, ReactNode> = {
    processes: (
      <ProcessesView active={view === "processes"} />
    ),
    performance: <PerformanceView active={view === "performance"} systemInfo={systemInfo} />,
    home: <HomeView active={view === "home"} securityReport={securityReport} onSecurityReport={setSecurityReport} onOpen={(t: HomeTarget) => open(t)} />,
    ai: <AiView active={view === "ai"} />,
    disks: <DisksView active={view === "disks"} />,
    packages: <PackagesView active={view === "packages"} />,
    identity: <IdentityView active={view === "identity"} />,
    updates: <UpdatesView active={view === "updates"} />,
    history: <HistoryView active={view === "history"} />,
    backups: <BackupsView active={view === "backups"} onOpenDisks={() => open("disks")} />,
    space: <SpaceView active={view === "space"} onOpenMaintenance={() => open("maintenance")} />,
    modes: <ModesView active={view === "modes"} previewRequest={previewRequest} />,
    devservices: <DevServicesView active={view === "devservices"} onOpenModes={() => open("modes")} />,
    containers: <ContainersView active={view === "containers"} onOpenDevServices={() => open("devservices")} />,
    services: <SystemServicesView active={view === "services"} />,
    network: <NetworkView active={view === "network"} />,
    versions: <VersionsView active={view === "versions"} />,
    projects: <ProjectsView active={view === "projects"} onOpenSettings={() => open("settings")} />,
    applications: <ApplicationsView active={view === "applications"} />,
    accounts: <AccountsView active={view === "accounts"} />,
    migration: <MigrationView />,
    startup: <StartupView active={view === "startup"} />,
    maintenance: <MaintenanceView active={view === "maintenance"} />,
    security: <SecurityView active={view === "security"} report={securityReport} onReport={setSecurityReport} />,
    guide: <GuideView />,
    settings: <SettingsView />,
  };

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-logo" aria-hidden>
            <Activity size={18} />
          </span>
          <span className="brand-name">Admin Tasks</span>
        </div>
        <button className="nav-item palette-trigger" onClick={() => setPaletteOpen(true)} title="Buscar pestaña o tarea (Ctrl+K)">
          <Command size={18} aria-hidden />
          <span>Buscar…</span>
          <kbd>Ctrl K</kbd>
        </button>
        <nav aria-label="Secciones" className="nav">
          {visibleSections.map((section) => (
            <div key={section.title || "extra"} className="nav-section">
              {section.title && <span className="nav-title">{section.title}</span>}
              {section.items.map(({ id, label, icon: Icon }) => {
                const index = NAV.findIndex((n) => n.id === id);
                return (
                  <button
                    key={id}
                    className={`nav-item ${view === id ? "is-active" : ""}`}
                    onClick={() => open(id)}
                    aria-current={view === id ? "page" : undefined}
                    title={index < 10 ? `${label} (Ctrl+${(index + 1) % 10})` : label}
                  >
                    <Icon size={18} aria-hidden />
                    <span>{label}</span>
                  </button>
                );
              })}
            </div>
          ))}
        </nav>
        <button className="nav-item" onClick={toggleMode} title={uiMode === "simple" ? "Mostrar todas las pestañas" : "Mostrar solo lo esencial"}>
          {uiMode === "simple" ? <ToggleLeft size={18} aria-hidden /> : <ToggleRight size={18} aria-hidden />}
          <span>{uiMode === "simple" ? "Modo sencillo" : "Modo avanzado"}</span>
        </button>
        <SidebarFoot />
      </aside>
      <main className="content">
        {NAV.filter(({ id }) => visited.includes(id) || ALWAYS_LOADED.has(id) && visitedOnce.current.has(id)).map(({ id }) => (
          <Pane key={id} id={id} active={view === id}>
            {panes[id]}
          </Pane>
        ))}
      </main>
      <CommandPalette
        open={paletteOpen}
        items={NAV.filter((n) => uiMode === "advanced" || SIMPLE_VIEWS.has(n.id)).map<PaletteItem>((n) => ({
          id: n.id,
          label: n.label,
          section: SECTIONS.find((s) => s.items.includes(n))?.title || "General",
          icon: n.icon,
          keywords: KEYWORDS[n.id],
        }))}
        onSelect={(id) => open(id as ViewId)}
        onClose={() => setPaletteOpen(false)}
      />
      <Onboarding
        open={showOnboarding}
        onDone={(m) => {
          setMode(m);
          setShowOnboarding(false);
        }}
        onOpen={(v) => open(v)}
      />
    </div>
  );
}
