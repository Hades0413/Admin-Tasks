// Espejo de los DTOs de `src-tauri/src/domain`. Mantener sincronizado.

export interface ProcessInfo {
  pid: number;
  parentPid: number | null;
  name: string;
  user: string;
  cpu: number;
  memory: number;
  diskReadBps: number;
  diskWriteBps: number;
  threads: number;
  status: string;
  command: string;
  exe: string | null;
  startTime: number;
  owned: boolean;
}

export type KillMode = "terminate" | "kill";

export interface PerformanceSample {
  timestampMs: number;
  cpuTotal: number;
  cpuPerCore: number[];
  cpuFreqMhz: number;
  memUsed: number;
  memTotal: number;
  memAvailable: number;
  swapUsed: number;
  swapTotal: number;
  netRxBps: number;
  netTxBps: number;
  diskReadBps: number;
  diskWriteBps: number;
  disks: DiskIoSample[];
  gpus: GpuSample[];
  loadAvg: [number, number, number];
  uptimeSecs: number;
}

export interface DiskIoSample {
  name: string;
  model: string;
  kind: string;
  sizeBytes: number;
  readBps: number;
  writeBps: number;
  activePct: number;
  mounts: string[];
}

export interface GpuSample {
  index: number;
  name: string;
  vendor: string;
  utilization: number | null;
  memoryUtilization: number | null;
  memUsed: number | null;
  memTotal: number | null;
  temperatureC: number | null;
  powerW: number | null;
  encoder: number | null;
  decoder: number | null;
  clockMhz: number | null;
}

export interface SystemInfo {
  hostname: string;
  os: string;
  kernel: string;
  arch: string;
  cpuBrand: string;
  physicalCores: number | null;
  logicalCores: number;
  bootTime: number;
}

export interface DiskInfo {
  name: string;
  mountPoint: string;
  fileSystem: string;
  total: number;
  available: number;
  removable: boolean;
}

export type ServiceScope = "system" | "user";
export type ServiceAction = "start" | "stop" | "restart" | "enable" | "disable";

export interface UnitStatus {
  name: string;
  description: string;
  loadState: string;
  activeState: string;
  subState: string;
  unitFileState: string | null;
  scope: ServiceScope;
}

export interface DevService {
  id: string;
  name: string;
  category: string;
  description: string;
  ports: number[];
  scope: ServiceScope;
  unit: string | null;
  installed: boolean;
  activeState: string;
  subState: string;
  unitFileState: string | null;
  riskNote: string | null;
  autoDetected: boolean;
}

export interface PortMapping {
  hostIp: string | null;
  hostPort: number | null;
  containerPort: number;
  protocol: string;
}

export interface ContainerInfo {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  ports: PortMapping[];
  composeProject: string | null;
  created: number;
}

export type ContainerAction = "start" | "stop" | "restart";

export type Severity = "critical" | "high" | "medium" | "low" | "info";
export type CheckStatus = "pass" | "fail" | "error";

export interface Finding {
  checkId: string;
  category: string;
  title: string;
  severity: Severity;
  status: CheckStatus;
  summary: string;
  details: string[];
  remediation: string | null;
  commands: string[];
  fix: string | null;
  fixLabel: string | null;
}

export interface SecurityReport {
  generatedAtMs: number;
  durationMs: number;
  score: number;
  findings: Finding[];
}

export interface ListeningSocket {
  protocol: string;
  address: string;
  port: number;
  exposed: boolean;
  pid: number | null;
  process: string | null;
  container: string | null;
  /** Servicio de systemd que abre el puerto (detener / no arrancar al iniciar). */
  unit: string | null;
  unitScope: ServiceScope | null;
  service: string | null;
}

export interface FirewallStatus {
  installed: boolean;
  active: boolean;
  blocksIncoming: boolean;
}

export interface ConfigPaths {
  configDir: string | null;
  scanRoots: string[];
}

// ── Seguridad: arreglos, conexiones, Trivy ──

export interface Connection {
  protocol: string;
  local: string;
  localPort: number;
  remote: string;
  remotePort: number;
  state: string;
  pid: number | null;
  process: string | null;
  service: string | null;
}

export interface Vulnerability {
  id: string;
  package: string;
  installed: string;
  fixed: string | null;
  severity: string;
  title: string;
}

export interface ImageScan {
  image: string;
  ok: boolean;
  error: string | null;
  critical: number;
  high: number;
  fixable: number;
  top: Vulnerability[];
}

// ── Tareas largas ──

export interface TaskReport {
  task: string;
  ok: boolean;
  message: string;
  freedBytes: number;
  output: string;
  /** Paquetes de apt que siguen retenidos tras actualizar el sistema. */
  keptBack: number;
}

// ── Mantenimiento ──

export type Risk = "safe" | "moderate" | "careful";

export interface CleanupItem {
  id: string;
  title: string;
  description: string;
  group: string;
  risk: Risk;
  requiresRoot: boolean;
  defaultSelected: boolean;
  sizeBytes: number | null;
  note: string | null;
}

export type DiagStatus = "ok" | "info" | "warning" | "error";

export interface DiagnosticItem {
  id: string;
  title: string;
  status: DiagStatus;
  summary: string;
  details: string[];
  action: string | null;
  actionLabel: string | null;
}

export interface SmartSummary {
  device: string;
  model: string | null;
  passed: boolean | null;
  temperatureC: number | null;
  powerOnHours: number | null;
  powerCycles: number | null;
  reallocatedSectors: number | null;
  pendingSectors: number | null;
  uncorrectableSectors: number | null;
  percentageUsed: number | null;
  mediaErrors: number | null;
  availableSpare: number | null;
  dataWrittenBytes: number | null;
  verdict: "good" | "warning" | "bad" | "unknown";
  warnings: string[];
}

// ── Sistema ──

export interface AlertSettings {
  enabled: boolean;
  cpu_percent: number;
  cpu_seconds: number;
  memory_percent: number;
  disk_free_percent: number;
  gpu_temperature_c: number;
  failed_services: boolean;
  new_exposed_ports: boolean;
  disk_errors: boolean;
  check_updates: boolean;
  stale_backup: boolean;
}

/** Igual que settings.toml (snake_case). */
export interface Settings {
  scan_roots: string[];
  max_scan_depth: number;
  skip_dirs: string[];
  close_to_tray: boolean;
  history_days: number;
  alerts: AlertSettings;
  always_on_apps: string[];
  project_roots: string[];
  project_scan_depth: number;
  ai: AiSettings;
  restore_point_before_update: boolean;
  backup: BackupSettings;
}

export interface AiSettings {
  provider: string;
  anthropic_model: string;
  openai_model: string;
  gemini_model: string;
  ollama_model: string;
  ollama_url: string;
  dotfiles_dir: string;
}

export interface ConfigFile {
  path: string;
  content: string;
  exists: boolean;
}

export type HistoryRange = "1h" | "24h" | "7d" | "30d";

export interface HistoryPoint {
  ts: number;
  cpu: number;
  mem: number;
  netRx: number;
  netTx: number;
  diskRead: number;
  diskWrite: number;
  gpu: number | null;
  gpuTemp: number | null;
}

export interface StartupApp {
  file: string;
  name: string;
  comment: string;
  exec: string;
  enabled: boolean;
  origin: "system" | "user" | "override";
  running: boolean;
  otherDesktop: boolean;
  systemComponent: boolean;
}

export interface Profile {
  id: string;
  name: string;
  description: string;
  icon: string | null;
  startServices: string[];
  stopServices: string[];
  startCompose: string[];
  stopCompose: string[];
  stopAllCompose: boolean;
  stopAppCategories: AppCategory[];
  stopApps: string[];
  powerProfile: string | null;
  doNotDisturb: boolean | null;
  pauseIndexing: boolean;
}

// ── Modos ──

export type AppCategory = "game" | "dev" | "general";

export interface AppStatus {
  id: string;
  name: string;
  category: AppCategory;
  installed: boolean;
  running: boolean;
  alwaysOn: boolean;
  desktopId: string | null;
}

export interface ModePreview {
  profile: Profile;
  closeApps: AppStatus[];
  keptApps: AppStatus[];
  stopServices: string[];
  startServices: string[];
  powerProfile: string | null;
  doNotDisturb: boolean | null;
  pauseIndexing: boolean;
}

export interface ModeState {
  profileId: string;
  profileName: string;
  appliedAt: number;
  closedApps: string[];
  powerBefore: string | null;
  dndBefore: boolean | null;
  indexerPaused: string | null;
  stoppedServices: string[];
  startedServices: string[];
}

// ── Gestores de versiones ──

export interface ManagerInfo {
  id: string;
  name: string;
  languages: string[];
  versions: number;
  activeInShell: boolean;
  path: string;
}

export interface ManagerConflict {
  language: string;
  managers: string[];
  message: string;
}

export interface ManagersReport {
  managers: ManagerInfo[];
  conflicts: ManagerConflict[];
}

// ── Proyectos ──

export interface GitInfo {
  branch: string;
  changedFiles: number;
  ahead: number;
  behind: number;
  lastCommit: number | null;
  /** Error de git si el repositorio está dañado. */
  broken: string | null;
}

export interface VersionReq {
  tool: string;
  requested: string;
  source: string;
  installed: boolean | null;
}

export interface Artifact {
  name: string;
  sizeBytes: number;
}

export interface ProjectInfo {
  name: string;
  path: string;
  git: GitInfo | null;
  requirements: VersionReq[];
  artifacts: Artifact[];
  lastActivity: number | null;
}

export interface Alert {
  key: string;
  title: string;
  body: string;
}

// ── Versiones ──

export type ToolAction = "use" | "install" | "uninstall" | "update" | "wipe" | "prune";

export interface VersionInfo {
  id: string;
  label: string;
  version: string;
  path: string;
  sizeBytes: number | null;
  isCurrent: boolean;
  isLts: boolean;
  eol: string | null;
  extra: string[];
  removable: boolean;
  canWipe: boolean;
  /** Parche antiguo de una serie que ya tienes más nueva. */
  outdated: boolean;
}

export interface ToolchainInfo {
  id: string;
  name: string;
  manager: string;
  versions: VersionInfo[];
  current: string | null;
  canSwitch: boolean;
  switchNeedsRoot: boolean;
  switchNeedsNewShell: boolean;
  canInstall: boolean;
  installPlaceholder: string | null;
  installSuggestions: string[];
  canUpdate: boolean;
  notes: string[];
  outdatedCount: number;
}

export interface ShellIntegration {
  enabled: boolean;
  rcFiles: string[];
  envFile: string;
  variables: Record<string, string>;
}

// ── Cuentas ──

export interface GroupInfo {
  name: string;
  risk: "admin" | "root" | "high" | "medium" | "low";
  description: string;
}

export interface Account {
  name: string;
  uid: number;
  fullName: string;
  home: string;
  shell: string;
  canLogin: boolean;
  isAdmin: boolean;
  isCurrent: boolean;
  groups: GroupInfo[];
  otherGroups: string[];
}

export interface AccountsReport {
  accounts: Account[];
  manageableGroups: GroupInfo[];
  uid0Accounts: string[];
  adminCount: number;
}

// ── Niveles de seguridad ──

export interface LevelItem {
  fix: string;
  title: string;
  description: string;
  impact: string | null;
  needsPassword: boolean;
}

export interface SecurityLevel {
  id: string;
  name: string;
  description: string;
  items: LevelItem[];
}

// ── Formateo ──

export interface DestinationCheck {
  path: string;
  ok: boolean;
  sameDiskAsSystem: boolean;
  message: string;
}

export interface ExportSummary {
  path: string;
  items: [string, number][];
  warnings: string[];
}

// ── Aplicaciones ──

export type AppOrigin = "apt" | "deb" | "self" | "manual" | "appimage" | "snap" | "flatpak";

export interface AppInfo {
  id: string;
  name: string;
  path: string;
  version: string | null;
  origin: AppOrigin;
  package: string | null;
  ownedByUser: boolean;
  sizeBytes: number;
  updatedEpoch: number;
  leftoversBytes: number;
  hasLauncher: boolean;
  advice: string;
  protected: boolean;
}

export interface Residue {
  path: string;
  kind: string;
  sizeBytes: number;
  system: boolean;
}

export interface UninstallPlan {
  app: AppInfo;
  mainAction: string;
  needsPassword: boolean;
  aptRemovals: string[];
  blockedReason: string | null;
  residues: Residue[];
  running: boolean;
}

// ── Inicio (salud) ──

export interface MemoryHog {
  name: string;
  pssBytes: number;
  pids: number[];
}

export interface HealthSummary {
  cpuTempC: number | null;
  failedUnits: string[];
  rebootRequired: boolean;
  memoryPressure: number | null;
  topMemory: MemoryHog[];
}

// ── Identidad y claves ──

export interface AgentInfo {
  socket: string | null;
  kind: string;
  reachable: boolean;
  loadedKeys: string[];
  competing: string[];
}

export interface SshKey {
  file: string;
  kind: string;
  fingerprint: string;
  comment: string;
  hasPassphrase: boolean | null;
  permissionsOk: boolean;
  loaded: boolean;
}

export interface GitSigning {
  userName: string | null;
  userEmail: string | null;
  format: string | null;
  signingKey: string | null;
  commitsSigned: boolean;
  allowedSigners: boolean;
}

export interface PlaintextSecret {
  path: string;
  what: string;
  advice: string;
}

export interface IdentityReport {
  agent: AgentInfo;
  keys: SshKey[];
  git: GitSigning;
  ghStorage: string | null;
  ghUser: string | null;
  plaintext: PlaintextSecret[];
  warnings: string[];
}

// ── Actualizaciones ──

export interface UpdateItem {
  name: string;
  current: string | null;
  available: string;
  security: boolean;
  /** Nombre para mostrar cuando `name` es un identificador (apps .deb). */
  label: string | null;
  /** Aviso (p. ej. sin suma de verificación: no se instala sola). */
  note: string | null;
}

export interface UpdateSource {
  id: string;
  name: string;
  available: boolean;
  items: UpdateItem[];
  error: string | null;
  canUpdate: boolean;
  needsAuth: boolean;
  /** Retenidos que solo aplica la actualización completa (solo apt). */
  held: string[];
  fullUpgrade: FullUpgrade;
}

export interface FullUpgrade {
  installNew: string[];
  remove: string[];
}

// ── Espacio ──

export interface SizedEntry {
  label: string;
  path: string;
  sizeBytes: number;
}

export interface SpaceReport {
  home: SizedEntry[];
  known: SizedEntry[];
  games: SizedEntry[];
  bigFiles: SizedEntry[];
}

// ── Asistente IA ──

export interface AiProviderStatus {
  configured: string[];
}

/** Paso del plan tal como lo devuelve la IA (campos en snake_case, como el esquema). */
export interface PlanStep {
  action: "apt_install" | "flatpak_install" | "mise_use" | "manual";
  title: string;
  reason: string;
  packages: string[];
  app_id: string;
  tool: string;
  version: string;
  commands: string[];
}

export interface ValidatedStep {
  step: PlanStep;
  status: "ok" | "installed" | "invalid" | "manual";
  detail: string;
  executable: boolean;
}

export interface AiAnswer {
  provider: string;
  model: string;
  summary: string;
  warnings: string[];
  steps: ValidatedStep[];
  inputTokens: number;
  outputTokens: number;
}

// ── Discos ──

export interface Partition {
  name: string;
  path: string;
  fstype: string | null;
  label: string | null;
  uuid: string | null;
  size: number;
  used: number | null;
  available: number | null;
  mountpoint: string | null;
  system: boolean;
  inFstab: boolean;
  fstabManaged: boolean;
  undetected: boolean;
}

export interface Disk {
  name: string;
  path: string;
  model: string | null;
  size: number;
  transport: string | null;
  rotational: boolean;
  removable: boolean;
  partitions: Partition[];
  ioErrors: number;
  /** Velocidad del enlace USB en Mbit/s (480 = USB 2.0). */
  usbSpeedMbps: number | null;
}

// ── Instalar apps (.deb / AppImage) ──

export interface Installable {
  path: string;
  fileName: string;
  kind: "deb" | "appimage";
  sizeBytes: number;
  name: string;
  version: string | null;
  architecture: string | null;
  maintainer: string | null;
  description: string | null;
  archOk: boolean;
}

export interface InstalledAppImage {
  name: string;
  dir: string;
  sizeBytes: number;
  hasLauncher: boolean;
}

// ── Apariencia del escritorio ──

export interface DesktopAppearance {
  colorScheme: string;
  gtkTheme: string;
  colors: Record<string, string>;
  /** El backend avisa de los cambios: no hace falta sondear. */
  watched: boolean;
}

// ── Historial, puntos de restauración y herramientas (0.8.0) ──
export interface ActionEntry {
  id: number;
  title: string;
  action: string;
  ok: boolean;
  undo?: string;
  undone: boolean;
}

export interface TimeshiftStatus {
  installed: boolean;
  configured: boolean;
  mode: string;
  schedules: string[];
}

export interface Snapshot {
  name: string;
  tags: string;
  description: string;
}

export interface SnapshotList {
  device: string;
  free: string;
  snapshots: Snapshot[];
}

export interface RecommendedTool {
  id: string;
  name: string;
  group: string;
  why: string;
  source: "apt" | "flatpak";
  package: string;
  installed: boolean;
}

// ── Copias, rescate y tareas largas (0.9.0) ──
export interface BackupSettings {
  repo: string;
  paths: string[];
  excludes: string[];
  schedule: "off" | "daily" | "weekly";
  keep_daily: number;
  keep_weekly: number;
  keep_monthly: number;
}

export interface LastRun {
  attemptMs: number;
  ok: boolean;
  message: string;
  lastOkMs: number;
  filesNew: number;
  filesChanged: number;
  dataAdded: number;
  totalBytes: number;
  unreadable: number;
  lastPruneMs: number;
}

export interface BackupStatus {
  resticInstalled: boolean;
  passwordSaved: boolean;
  initialized: boolean;
  reachable: boolean;
  repoNeedsAutomount: boolean;
  timerActive: boolean;
  settings: BackupSettings;
  last: LastRun | null;
}

export interface BackupSnapshot {
  id: string;
  shortId: string;
  time: string;
  paths: string[];
  hostname: string;
}

export interface JobStatus {
  kind: string;
  running: boolean;
  progress: number | null;
  message: string;
  ok: boolean | null;
  summary: string;
  problems: string[];
  startedMs: number;
  finishedMs: number | null;
}

export interface RescuePlan {
  source: string;
  destination: string;
  sourceUsed: number;
  destinationFree: number;
  warnings: string[];
}
