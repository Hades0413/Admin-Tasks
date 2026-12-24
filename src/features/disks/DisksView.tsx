import { AlertTriangle, HardDrive, LifeBuoy, Pencil, Loader2, Lock, RefreshCw, Usb } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, type Disk, type Partition, type SmartSummary } from "../../api";
import { ErrorBanner, Loading, Meter, PageHeader } from "../../components/Common";
import { Modal } from "../../components/Modal";
import { Switch } from "../../components/Switch";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";
import { RescueModal } from "./RescueModal";

/** Discos y particiones (como la app Discos): montar, montar al iniciar y salud SMART. Sin formatear ni particionar. */
export function DisksView({ active }: { active: boolean }) {
  const toast = useToast();
  const { data: disks, error, loading, refresh } = usePolling(api.disks.list, 15_000, active);
  const [busy, setBusy] = useState<string | null>(null);
  const [smart, setSmart] = useState<{ device: string; data: SmartSummary | null; error?: string } | null>(null);
  const [rescuing, setRescuing] = useState<Disk | null>(null);
  const [renaming, setRenaming] = useState<Partition | null>(null);
  const [newLabel, setNewLabel] = useState("");
  const labelOk = /^[A-Za-z0-9_][A-Za-z0-9_-]{0,15}$/.test(newLabel);

  const run = async (key: string, fn: () => Promise<{ ok: boolean; message: string }>) => {
    setBusy(key);
    try {
      const r = await fn();
      toast.push(r.ok ? "success" : "error", r.message);
      await refresh();
    } catch (err) {
      notifyError(toast, err, "No se pudo completar");
    } finally {
      setBusy(null);
    }
  };

  const openSmart = async (device: string) => {
    setSmart({ device, data: null });
    try {
      setSmart({ device, data: await api.maintenance.smart(device) });
    } catch (err) {
      setSmart({ device, data: null, error: errorMessage(err) });
    }
  };

  return (
    <section className="view">
      <PageHeader title="Discos" subtitle="Monta tus discos, haz que se monten solos al encender y revisa su salud">
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>
      <ErrorBanner error={error} />
      {loading && !disks && <Loading label="Leyendo discos…" />}

      {(disks ?? []).map((d) => (
        <div key={d.path} className="card">
          <header className="toolbar">
            <div>
              <h3>
                {d.removable || d.transport === "usb" ? <Usb size={16} /> : <HardDrive size={16} />} {d.model ?? d.name}
              </h3>
              <span className="muted small">
                {d.path} · {formatBytes(d.size)} · {d.transport?.toUpperCase() ?? "?"}
                {d.usbSpeedMbps !== null && ` ${usbLabel(d.usbSpeedMbps)}`} · {d.rotational ? "disco mecánico" : "SSD"}
              </span>
            </div>
            <div className="btn-group">
              {d.partitions.some((p) => !p.system) && (
                <button className={`btn btn-small ${d.ioErrors > 0 ? "btn-primary" : ""}`} onClick={() => setRescuing(d)} title="Copiar todo lo legible a otro disco">
                  <LifeBuoy size={13} /> Rescatar datos
                </button>
              )}
              <button className="btn btn-small" onClick={() => void openSmart(d.name)}>
                Salud (SMART)
              </button>
            </div>
          </header>
          {d.usbSpeedMbps !== null && d.usbSpeedMbps <= 480 && (
            <p className="banner banner-warn small">
              Conectado a USB 2.0 (máx. ~35 MB/s). Si la caja o el adaptador es USB 3, conéctalo directamente a un puerto USB 3 del equipo
              (suelen ser azules), sin hub: irá 3–4 veces más rápido.
            </p>
          )}
          {d.ioErrors > 0 && (
            <p className="banner banner-warn small">
              <AlertTriangle size={14} /> {d.ioErrors} error(es) de lectura del disco desde que encendiste el equipo. Puede tener sectores dañados: revisa su salud y copia lo importante a otro disco.
            </p>
          )}
          <ul className="version-list">
            {d.partitions.map((p) => (
              <PartitionRow key={p.path} p={p} busy={busy} onMount={(m) => void run(`${p.path}:mount`, () => api.disks.mount(p.path, m))} onAutomount={(e) => void run(`${p.path}:auto`, () => api.disks.automount(p.path, e))} onRename={() => { setNewLabel(p.label ?? ""); setRenaming(p); }} />
            ))}
            {d.partitions.length === 0 && <li className="muted small">Sin particiones con sistema de archivos.</li>}
          </ul>
        </div>
      ))}

      <Modal
        open={renaming !== null}
        title={`Cambiar nombre de ${renaming?.label ?? renaming?.name ?? ""}`}
        onClose={() => setRenaming(null)}
        footer={
          <button
            className="btn btn-primary"
            disabled={!labelOk || newLabel === renaming?.label}
            onClick={() => {
              const p = renaming;
              setRenaming(null);
              if (p) void run(`${p.path}:rename`, () => api.disks.rename(p.path, newLabel));
            }}
          >
            Cambiar nombre
          </button>
        }
      >
        <label className="form-row">
          <span className="form-label">Nombre nuevo</span>
          <input className="input" value={newLabel} maxLength={16} autoFocus onChange={(e) => setNewLabel(e.target.value)} />
          <span className={labelOk || !newLabel ? "muted small" : "warn-text small"}>Hasta 16 letras, números, «-» o «_», sin espacios (FAT: 11). Es el nombre que verás en Archivos; pide contraseña y se puede deshacer en Historial.</span>
        </label>
      </Modal>

      <RescueModal disk={rescuing} disks={disks ?? []} onClose={() => setRescuing(null)} />

      <Modal open={smart !== null} title={`Salud de ${smart?.device ?? ""}`} onClose={() => setSmart(null)}>
        {smart && !smart.data && !smart.error && <Loading label="Consultando SMART…" />}
        {smart?.error && <p className="warn-text">{smart.error}</p>}
        {smart?.data && <SmartDetails s={smart.data} />}
      </Modal>
    </section>
  );
}

function PartitionRow({ p, busy, onMount, onAutomount, onRename }: { p: Partition; busy: string | null; onMount: (mount: boolean) => void; onAutomount: (enabled: boolean) => void; onRename: () => void }) {
  const used = p.used !== null && p.size > 0 ? (p.used / p.size) * 100 : null;
  const isBusy = busy?.startsWith(p.path) ?? false;
  return (
    <li>
      <div className="version-main">
        <strong>{p.label ?? p.name}</strong>
        <span className="tag">{p.fstype ?? (p.undetected ? "no detectado" : "sin formato")}</span>
        {p.system && (
          <span className="pill pill-muted" title="Partición del sistema: no se ofrecen acciones">
            <Lock size={11} /> sistema
          </span>
        )}
        {p.mountpoint ? <span className="pill pill-ok">Montada</span> : <span className="pill pill-muted">Sin montar</span>}
      </div>
      <div className="muted small">
        {p.path} · {formatBytes(p.size)}
        {p.mountpoint && ` · ${p.mountpoint}`}
        {p.available !== null && ` · ${formatBytes(p.available)} libres`}
      </div>
      {used !== null && <Meter value={used} />}
      {p.undetected && !p.inFstab && (
        <p className="muted small">
          El sistema no reconoce su formato (pasa en discos con sectores dañados en la zona donde se busca). Admin Tasks puede identificarlo como administrador y, si es ext4, montarlo ahora y al iniciar por su número de serie.
        </p>
      )}
      {!p.system && p.undetected && (
        <div className="version-actions">
          {isBusy && <Loader2 size={14} className="spin" />}
          <span title="Identifica el sistema de archivos y lo monta ahora y al encender (nofail; si detecta errores pasa a solo lectura)">
            <Switch checked={p.inFstab} disabled={isBusy || (p.inFstab && !p.fstabManaged)} onChange={onAutomount} label="Identificar y montar al iniciar" />
          </span>
          <button className="icon-btn" disabled={isBusy} onClick={onRename} title="Cambiar nombre" aria-label="Cambiar nombre">
            <Pencil size={14} />
          </button>
        </div>
      )}
      {!p.system && p.fstype && (
        <div className="version-actions">
          {isBusy && <Loader2 size={14} className="spin" />}
          <button className="btn btn-small" disabled={isBusy} onClick={() => onMount(!p.mountpoint)}>
            {p.mountpoint ? "Desmontar" : "Montar"}
          </button>
          <button className="icon-btn" disabled={isBusy} onClick={onRename} title="Cambiar nombre" aria-label="Cambiar nombre">
            <Pencil size={14} />
          </button>
          {p.uuid && (
            <span title={p.inFstab && !p.fstabManaged ? "Está en /etc/fstab pero no la añadió Admin Tasks: edítala a mano" : "Montarla automáticamente al encender (nofail: el equipo arranca aunque falte)"}>
              <Switch checked={p.inFstab} disabled={isBusy || (p.inFstab && !p.fstabManaged)} onChange={onAutomount} label="Montar al iniciar" />
            </span>
          )}
        </div>
      )}
    </li>
  );
}

const VERDICT: Record<SmartSummary["verdict"], { label: string; cls: string }> = {
  good: { label: "Buena", cls: "pill-ok" },
  warning: { label: "Vigilar", cls: "pill-warn" },
  bad: { label: "Mala: haz copia de seguridad ya", cls: "pill-bad" },
  unknown: { label: "Desconocida", cls: "pill-muted" },
};

function SmartDetails({ s }: { s: SmartSummary }) {
  const v = VERDICT[s.verdict];
  const rows: [string, string | null][] = [
    ["Modelo", s.model],
    ["Temperatura", s.temperatureC !== null ? `${s.temperatureC} °C` : null],
    ["Horas encendido", s.powerOnHours !== null ? `${s.powerOnHours.toLocaleString()} h` : null],
    ["Encendidos", s.powerCycles?.toLocaleString() ?? null],
    ["Desgaste (SSD)", s.percentageUsed !== null ? `${s.percentageUsed} %` : null],
    ["Reserva disponible (SSD)", s.availableSpare !== null ? `${s.availableSpare} %` : null],
    ["Datos escritos", s.dataWrittenBytes !== null ? formatBytes(s.dataWrittenBytes) : null],
    ["Sectores reasignados", s.reallocatedSectors?.toString() ?? null],
    ["Sectores pendientes", s.pendingSectors?.toString() ?? null],
    ["Sectores irrecuperables", s.uncorrectableSectors?.toString() ?? null],
    ["Errores de medio", s.mediaErrors?.toString() ?? null],
  ];
  return (
    <>
      <p>
        Estado: <span className={`pill ${v.cls}`}>{v.label}</span>
      </p>
      <ul className="version-list">
        {rows
          .filter(([, val]) => val !== null)
          .map(([k, val]) => (
            <li key={k}>
              <div className="version-main">
                <span>{k}</span>
              </div>
              <div className="version-actions mono small">{val}</div>
            </li>
          ))}
      </ul>
    </>
  );
}

/** Nombre comercial de la velocidad USB negociada. */
function usbLabel(mbps: number): string {
  if (mbps >= 20000) return "3.2 (20 Gbit/s)";
  if (mbps >= 10000) return "3.2 (10 Gbit/s)";
  if (mbps >= 5000) return "3.0 (5 Gbit/s)";
  if (mbps >= 480) return "2.0";
  return "1.1";
}
