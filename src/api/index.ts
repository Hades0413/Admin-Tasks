import { call } from "./client";
import type {
  ActionEntry,
  FirewallStatus,
  FullUpgrade,
  BackupSettings,
  BackupSnapshot,
  BackupStatus,
  JobStatus,
  RescuePlan,
  RecommendedTool,
  SnapshotList,
  TimeshiftStatus,
  AppInfo,
  DesktopAppearance,
  Disk,
  Installable,
  InstalledAppImage,
  AiAnswer,
  AiProviderStatus,
  PlanStep,
  HealthSummary,
  IdentityReport,
  SpaceReport,
  UpdateSource,
  AppStatus,
  ManagersReport,
  ModePreview,
  ModeState,
  ProjectInfo,
  UninstallPlan,
  AccountsReport,
  DestinationCheck,
  ExportSummary,
  SecurityLevel,
  ShellIntegration,
  ToolAction,
  ToolchainInfo,
  CleanupItem,
  ConfigFile,
  ConfigPaths,
  Connection,
  DiagnosticItem,
  HistoryPoint,
  HistoryRange,
  ImageScan,
  Profile,
  Settings,
  SmartSummary,
  StartupApp,
  TaskReport,
  ContainerAction,
  ContainerInfo,
  DevService,
  DiskInfo,
  KillMode,
  ListeningSocket,
  PerformanceSample,
  ProcessInfo,
  SecurityReport,
  ServiceAction,
  ServiceScope,
  SystemInfo,
  UnitStatus,
} from "./types";

/** Fachada tipada sobre los comandos de Tauri. Única puerta de acceso al backend. */
export const api = {
  system: {
    info: () => call<SystemInfo>("get_system_info"),
    performanceHistory: () => call<PerformanceSample[]>("get_performance_history"),
    disks: () => call<DiskInfo[]>("list_disks"),
  },
  processes: {
    list: () => call<ProcessInfo[]>("list_processes"),
    kill: (pid: number, mode: KillMode) => call<void>("kill_process", { pid, mode }),
  },
  devServices: {
    list: () => call<DevService[]>("list_dev_services"),
    action: (id: string, action: ServiceAction) => call<DevService>("dev_service_action", { id, action }),
  },
  systemServices: {
    list: (scope: ServiceScope) => call<UnitStatus[]>("list_system_services", { scope }),
    action: (unit: string, scope: ServiceScope, action: ServiceAction) =>
      call<UnitStatus>("system_service_action", { unit, scope, action }),
  },
  containers: {
    list: () => call<ContainerInfo[]>("list_containers"),
    action: (id: string, action: ContainerAction) => call<void>("container_action", { id, action }),
    logs: (id: string, lines: number) => call<string[]>("container_logs", { id, lines }),
  },
  security: {
    /** maxAgeSecs > 0: acepta una auditoría reciente (Inicio); sin él, siempre nueva. */
    scan: (maxAgeSecs = 0) => call<SecurityReport>("run_security_scan", { maxAgeSecs }),
    ports: () => call<ListeningSocket[]>("list_listening_ports"),
    firewall: () => call<FirewallStatus>("firewall_status"),
    connections: () => call<Connection[]>("list_connections"),
    config: () => call<ConfigPaths>("get_config_paths"),
    applyFix: (fix: string) => call<TaskReport>("apply_security_fix", { fix }),
    trivyEngine: () => call<string | null>("trivy_engine"),
    scanImages: () => call<ImageScan[]>("scan_container_images"),
  },
  maintenance: {
    scanCleanup: () => call<CleanupItem[]>("scan_cleanup"),
    runCleanup: (ids: string[]) => call<TaskReport[]>("run_cleanup", { ids }),
    diagnostics: () => call<DiagnosticItem[]>("run_diagnostics"),
    action: (action: string) => call<TaskReport>("run_maintenance_action", { action }),
    smart: (device: string) => call<SmartSummary>("smart_report", { device }),
  },
  logs: {
    service: (unit: string, scope: ServiceScope, lines: number) => call<string[]>("service_logs", { unit, scope, lines }),
    container: (id: string, lines: number) => call<string[]>("container_logs", { id, lines }),
  },
  settings: {
    get: () => call<Settings>("get_settings"),
    save: (settings: Settings) => call<Settings>("save_settings", { settings }),
    appAutostart: () => call<boolean>("get_app_autostart"),
    setAppAutostart: (enabled: boolean) => call<void>("set_app_autostart", { enabled }),
    readFile: (kind: "catalog" | "profiles" | "apps") => call<ConfigFile>("read_config_file", { kind }),
    writeFile: (kind: "catalog" | "profiles" | "apps", content: string) => call<void>("write_config_file", { kind, content }),
  },
  jobs: {
    status: (kind: "backup" | "rescue" | "restore") => call<JobStatus | null>("job_status", { kind }),
    cancel: (kind: "backup" | "rescue" | "restore") => call<void>("job_cancel", { kind }),
  },
  backup: {
    status: () => call<BackupStatus>("backup_status"),
    configure: (config: BackupSettings) => call<BackupStatus>("backup_configure", { config }),
    init: () => call<string>("backup_init"),
    start: () => call<void>("backup_start"),
    snapshots: () => call<BackupSnapshot[]>("backup_snapshots"),
    restore: (id: string, include: string | null) => call<string>("backup_restore", { id, include }),
    check: () => call<[boolean, string]>("backup_check"),
    revealPassword: () => call<string>("backup_reveal_password"),
    setPassword: (password: string) => call<void>("backup_set_password", { password }),
  },
  rescue: {
    plan: (source: string, destination: string) => call<RescuePlan>("rescue_plan", { source, destination }),
    start: (source: string, destination: string) => call<RescuePlan>("rescue_start", { source, destination }),
  },
  appConfig: {
    defaultPath: () => call<string>("config_default_path"),
    exportTo: (path: string) => call<string>("export_config", { path }),
    importFrom: (path: string) => call<Settings>("import_config", { path }),
  },
  appWindow: {
    pending: () => call<{ event: string; payload: string }[]>("take_pending_events"),
  },
  metrics: {
    setLive: (live: boolean) => call<void>("set_live_metrics", { live }),
  },
  history: {
    get: (range: HistoryRange) => call<HistoryPoint[]>("get_history", { range }),
  },
  startup: {
    list: () => call<StartupApp[]>("list_startup_apps"),
    set: (file: string, enabled: boolean) => call<void>("set_startup_app", { file, enabled }),
    reset: (file: string) => call<void>("reset_startup_app", { file }),
  },
  toolchains: {
    list: () => call<ToolchainInfo[]>("list_toolchains"),
    action: (tool: string, action: ToolAction, target: string) => call<TaskReport>("toolchain_action", { tool, action, target }),
    shell: () => call<ShellIntegration>("shell_integration_status"),
    setShell: (enabled: boolean) => call<ShellIntegration>("set_shell_integration", { enabled }),
  },
  accounts: {
    list: () => call<AccountsReport>("list_accounts"),
    action: (action: string, user: string, group?: string) => call<TaskReport>("account_action", { action, user, group: group ?? null }),
    sudoAudit: () => call<TaskReport>("sudo_audit"),
    openSettings: () => call<void>("open_users_settings"),
  },
  levels: {
    list: () => call<SecurityLevel[]>("list_security_levels"),
    apply: (level: string, fixes: string[]) => call<TaskReport[]>("apply_security_level", { level, fixes }),
  },
  applications: {
    list: () => call<AppInfo[]>("list_applications"),
    plan: (id: string) => call<UninstallPlan>("uninstall_plan", { id }),
    uninstall: (id: string, residues: string[]) => call<TaskReport[]>("uninstall_application", { id, residues }),
  },
  migration: {
    suggested: () => call<string>("migration_suggested_destination"),
    check: (path: string) => call<DestinationCheck>("check_migration_destination", { path }),
    export: (path: string) => call<ExportSummary>("export_environment", { path }),
  },
  profiles: {
    list: () => call<Profile[]>("list_profiles"),
    apply: (id: string) => call<TaskReport[]>("apply_profile", { id }),
  },
  modes: {
    apps: () => call<AppStatus[]>("list_mode_apps"),
    setAlwaysOn: (id: string, enabled: boolean) => call<string[]>("set_always_on", { id, enabled }),
    current: () => call<ModeState | null>("current_mode"),
    preview: (id: string) => call<ModePreview>("preview_mode", { id }),
    apply: (id: string) => call<TaskReport[]>("apply_mode", { id }),
    forceClose: (ids: string[]) => call<TaskReport[]>("force_close_apps", { ids }),
    restore: () => call<TaskReport[]>("restore_mode"),
  },
  managers: {
    list: () => call<ManagersReport>("list_version_managers"),
  },
  disks: {
    list: () => call<Disk[]>("list_block_devices"),
    mount: (path: string, mount: boolean) => call<TaskReport>("disk_mount", { path, mount }),
    automount: (path: string, enabled: boolean) => call<TaskReport>("disk_automount", { path, enabled }),
    rename: (path: string, label: string) => call<TaskReport>("disk_rename", { path, label }),
  },
  packages: {
    list: (extraDir: string | null) => call<Installable[]>("list_installables", { extraDir }),
    sha256: (path: string) => call<string>("package_sha256", { path }),
    installDeb: (path: string, sha256: string | null) => call<TaskReport>("install_deb", { path, sha256 }),
    installAppImage: (path: string, sha256: string | null, noSandbox: boolean) => call<TaskReport>("install_appimage", { path, sha256, noSandbox }),
    appimages: () => call<InstalledAppImage[]>("list_appimages"),
    removeAppImage: (name: string) => call<TaskReport>("remove_appimage", { name }),
  },
  ai: {
    status: () => call<AiProviderStatus>("ai_status"),
    setKey: (provider: string, key: string) => call<void>("ai_set_key", { provider, key }),
    deleteKey: (provider: string) => call<void>("ai_delete_key", { provider }),
    models: (provider: string) => call<string[]>("ai_list_models", { provider }),
    ask: (prompt: string) => call<AiAnswer>("ai_ask", { prompt }),
    execute: (steps: PlanStep[]) => call<TaskReport[]>("ai_execute", { steps }),
  },
  health: {
    summary: () => call<HealthSummary>("get_health_summary"),
  },
  appearance: {
    get: () => call<DesktopAppearance>("get_desktop_appearance"),
  },
  identity: {
    get: () => call<IdentityReport>("get_identity"),
  },
  actions: {
    list: () => call<ActionEntry[]>("list_actions"),
    undo: (id: number) => call<TaskReport>("undo_action", { id }),
    clear: () => call<void>("clear_actions"),
  },
  restore: {
    status: () => call<TimeshiftStatus>("timeshift_status"),
    list: () => call<SnapshotList>("timeshift_list"),
    create: () => call<TaskReport>("timeshift_create"),
    remove: (name: string) => call<TaskReport>("timeshift_delete", { name }),
    open: () => call<void>("open_timeshift"),
  },
  tools: {
    list: () => call<RecommendedTool[]>("list_recommended_tools"),
    install: (id: string) => call<TaskReport>("install_recommended_tool", { id }),
  },
  updates: {
    systemUpdate: () => call<TaskReport>("system_update"),
    /** `full-upgrade`: solo instala y quita lo que el usuario confirmó (`approved`). */
    systemFullUpgrade: (approved: FullUpgrade) => call<TaskReport>("system_full_upgrade", { approved }),
    /** maxAgeSecs > 0: acepta un resultado reciente (Inicio); sin él, siempre nuevo. */
    check: (maxAgeSecs = 0) => call<UpdateSource[]>("check_updates", { maxAgeSecs }),
    run: (id: string) => call<TaskReport>("run_update", { id }),
    /** Apps .deb del catálogo: descarga, verifica la suma oficial e instala (una contraseña). */
    debs: (packages: string[]) => call<TaskReport[]>("update_debs", { packages }),
  },
  space: {
    analyze: () => call<SpaceReport>("analyze_space"),
  },
  projects: {
    list: () => call<ProjectInfo[]>("list_projects"),
    clean: (path: string, names: string[]) => call<TaskReport[]>("clean_project_artifacts", { path, names }),
    installVersions: (path: string) => call<TaskReport>("install_project_versions", { path }),
  },
} as const;

export const PERFORMANCE_EVENT = "performance://sample";
export const PERFORMANCE_LITE_EVENT = "performance://lite";
export const PROGRESS_EVENT = "tasks://progress";
export const MODE_PREVIEW_EVENT = "modes://preview";
export const ALERT_EVENT = "alerts://new";
export const NAVIGATE_EVENT = "app://navigate";
export const APPEARANCE_EVENT = "appearance://changed";

export { ApiError, errorMessage } from "./client";
export type * from "./types";
