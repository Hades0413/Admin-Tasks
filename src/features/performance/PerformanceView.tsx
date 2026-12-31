import { HeartPulse } from "lucide-react";
import { memo, useMemo, useState } from "react";

import { api, type DiskIoSample, type GpuSample, type HistoryRange, type PerformanceSample, type SystemInfo } from "../../api";
import { Meter, PageHeader } from "../../components/Common";
import { LineChart, niceCeil } from "../../components/LineChart";
import { usePerformance } from "../../hooks/usePerformance";
import { usePolling } from "../../hooks/usePolling";
import { formatBitRate, formatBytes, formatDuration, formatPercent, formatRate } from "../../lib/format";
import { HistoryPanel } from "./HistoryPanel";
import { SmartModal } from "./SmartModal";

/** "cpu" | "memory" | "network" | "disk:<nombre>" | "gpu:<índice>" */
type ResourceId = string;

const COLORS = {
  cpu: "var(--c-cpu)",
  memory: "var(--c-mem)",
  disk: "var(--c-disk)",
  network: "var(--c-net)",
  gpu: "var(--c-gpu)",
  secondary: "var(--c-secondary)",
} as const;

interface Props {
  active: boolean;
  systemInfo: SystemInfo | undefined;
}

interface Tile {
  id: ResourceId;
  title: string;
  subtitle: string;
  value: string;
  values: number[];
  color: string;
  max?: number;
}

const gpuPct = (g: GpuSample | undefined) => g?.utilization ?? 0;
const findDisk = (s: PerformanceSample, name: string) => s.disks.find((d) => d.name === name);
const findGpu = (s: PerformanceSample, index: number) => s.gpus.find((g) => g.index === index);

export const PerformanceView = memo(function PerformanceView({ active, systemInfo }: Props) {
  // Solo se repinta con cada muestra mientras la pestaña está a la vista.
  const samples = usePerformance(active);
  const [resource, setResource] = useState<ResourceId>("cpu");
  const [range, setRange] = useState<HistoryRange | "live">("live");
  const last = samples.at(-1);

  const tiles = useMemo<Tile[]>(() => {
    if (!last) return [];
    const list: Tile[] = [
      {
        id: "cpu",
        title: "CPU",
        subtitle: "",
        value: `${formatPercent(last.cpuTotal)} · ${(last.cpuFreqMhz / 1000).toFixed(2)} GHz`,
        values: samples.map((s) => s.cpuTotal),
        color: COLORS.cpu,
        max: 100,
      },
      {
        id: "memory",
        title: "Memoria",
        subtitle: "",
        value: `${formatBytes(last.memUsed)} / ${formatBytes(last.memTotal)} (${formatPercent((last.memUsed / Math.max(1, last.memTotal)) * 100)})`,
        values: samples.map((s) => (s.memTotal ? (s.memUsed / s.memTotal) * 100 : 0)),
        color: COLORS.memory,
        max: 100,
      },
    ];
    last.disks.forEach((d, i) => {
      list.push({
        id: `disk:${d.name}`,
        title: `Disco ${i} (${d.mounts.length ? d.mounts.slice(0, 2).join(" ") : "sin montar"})`,
        subtitle: `${d.kind} · ${d.model || d.name}`,
        value: formatPercent(d.activePct),
        values: samples.map((s) => findDisk(s, d.name)?.activePct ?? 0),
        color: COLORS.disk,
        max: 100,
      });
    });
    list.push({
      id: "network",
      title: "Red",
      subtitle: "",
      value: `↓ ${formatBitRate(last.netRxBps)} · ↑ ${formatBitRate(last.netTxBps)}`,
      values: samples.map((s) => s.netRxBps + s.netTxBps),
      color: COLORS.network,
    });
    last.gpus.forEach((g) => {
      list.push({
        id: `gpu:${g.index}`,
        title: `GPU ${g.index}`,
        subtitle: g.name,
        value:
          g.utilization === null
            ? "uso no disponible"
            : `${formatPercent(g.utilization)}${g.temperatureC !== null ? ` · ${g.temperatureC} °C` : ""}`,
        values: samples.map((s) => gpuPct(findGpu(s, g.index))),
        color: COLORS.gpu,
        max: 100,
      });
    });
    return list;
  }, [samples, last]);

  // Si el recurso seleccionado desaparece (p. ej. se desconecta un USB) se vuelve a CPU.
  const selected = tiles.some((t) => t.id === resource) ? resource : "cpu";

  return (
    <section className="view">
      <PageHeader
        title="Rendimiento"
        subtitle={systemInfo ? `${systemInfo.hostname} · ${systemInfo.os} · kernel ${systemInfo.kernel}` : undefined}
      >
        <div className="segmented" role="tablist" aria-label="Rango">
          {(["live", "1h", "24h", "7d", "30d"] as const).map((r) => (
            <button key={r} className={range === r ? "is-active" : ""} onClick={() => setRange(r)}>
              {r === "live" ? "En vivo" : r.replace("h", " h").replace("d", " d")}
            </button>
          ))}
        </div>
      </PageHeader>
      {range !== "live" ? (
        <HistoryPanel range={range} active={active} />
      ) : (
      <div className="perf-layout">
        <nav className="perf-tiles" aria-label="Recursos">
          {tiles.map((t) => (
            <button key={t.id} className={`perf-tile ${selected === t.id ? "is-active" : ""}`} onClick={() => setResource(t.id)}>
              <div className="perf-tile-chart">
                <LineChart series={[{ values: t.values, color: t.color, fill: true }]} max={t.max} height={44} grid={false} />
              </div>
              <div>
                <strong className="ellipsis">{t.title}</strong>
                {t.subtitle && <span className="muted small ellipsis">{t.subtitle}</span>}
                <span className="muted small">{t.value}</span>
              </div>
            </button>
          ))}
        </nav>

        <div className="perf-detail card">
          {!last ? (
            <p className="muted">Recogiendo las primeras muestras…</p>
          ) : selected === "cpu" ? (
            <CpuDetail samples={samples} last={last} info={systemInfo} />
          ) : selected === "memory" ? (
            <MemoryDetail samples={samples} last={last} />
          ) : selected === "network" ? (
            <NetworkDetail samples={samples} last={last} />
          ) : selected.startsWith("disk:") ? (
            <DiskDetail active={active} samples={samples} name={selected.slice(5)} index={last.disks.findIndex((d) => `disk:${d.name}` === selected)} />
          ) : (
            <GpuDetail samples={samples} index={Number(selected.slice(4))} />
          )}
        </div>
      </div>
      )}
    </section>
  );
});

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="stat">
      <span className="muted small">{label}</span>
      <strong>{value}</strong>
    </div>
  );
}

function DetailHeader({ title, right }: { title: string; right?: string }) {
  return (
    <div className="detail-header">
      <h2>{title}</h2>
      {right && <span className="muted">{right}</span>}
    </div>
  );
}

function CpuDetail({ samples, last, info }: { samples: PerformanceSample[]; last: PerformanceSample; info: SystemInfo | undefined }) {
  const cores = last.cpuPerCore.length;
  const perCore = useMemo(
    () => Array.from({ length: cores }, (_, i) => samples.map((s) => s.cpuPerCore[i] ?? 0)),
    [samples, cores],
  );
  return (
    <>
      <DetailHeader title="CPU" right={info?.cpuBrand} />
      <p className="muted small">% de uso en 60 segundos</p>
      <LineChart series={[{ values: samples.map((s) => s.cpuTotal), color: COLORS.cpu, fill: true }]} max={100} height={200} label="Uso de CPU" />
      <div className="stats">
        <Stat label="Uso" value={formatPercent(last.cpuTotal)} />
        <Stat label="Velocidad" value={`${(last.cpuFreqMhz / 1000).toFixed(2)} GHz`} />
        <Stat label="Carga media (1/5/15 min)" value={last.loadAvg.map((l) => l.toFixed(2)).join(" / ")} />
        <Stat label="Tiempo activo" value={formatDuration(last.uptimeSecs)} />
        <Stat label="Núcleos" value={`${info?.physicalCores ?? "?"} físicos · ${cores} lógicos`} />
        <Stat label="Arquitectura" value={info?.arch ?? "—"} />
      </div>
      <h3 className="section-title">Por procesador lógico</h3>
      <div className="core-grid">
        {perCore.map((values, i) => (
          <div key={i} className="core-cell" title={`CPU ${i}: ${formatPercent(last.cpuPerCore[i] ?? 0)}`}>
            <LineChart series={[{ values, color: COLORS.cpu, fill: true }]} max={100} height={48} grid={false} />
            <span className="core-label">{i}</span>
          </div>
        ))}
      </div>
    </>
  );
}

function MemoryDetail({ samples, last }: { samples: PerformanceSample[]; last: PerformanceSample }) {
  const usedPct = last.memTotal ? (last.memUsed / last.memTotal) * 100 : 0;
  const swapPct = last.swapTotal ? (last.swapUsed / last.swapTotal) * 100 : 0;
  return (
    <>
      <DetailHeader title="Memoria" right={formatBytes(last.memTotal)} />
      <p className="muted small">% de uso de memoria</p>
      <LineChart
        series={[{ values: samples.map((s) => (s.memTotal ? (s.memUsed / s.memTotal) * 100 : 0)), color: COLORS.memory, fill: true }]}
        max={100}
        height={200}
        label="Uso de memoria"
      />
      <div className="stats">
        <Stat label="En uso" value={`${formatBytes(last.memUsed)} (${formatPercent(usedPct)})`} />
        <Stat label="Disponible" value={formatBytes(last.memAvailable)} />
        <Stat label="Swap" value={last.swapTotal ? `${formatBytes(last.swapUsed)} / ${formatBytes(last.swapTotal)}` : "Sin swap"} />
      </div>
      <h3 className="section-title">Composición</h3>
      <div className="meter-row">
        <span>RAM</span>
        <Meter value={usedPct} />
        <span className="muted small">{formatPercent(usedPct)}</span>
      </div>
      {last.swapTotal > 0 && (
        <div className="meter-row">
          <span>Swap</span>
          <Meter value={swapPct} />
          <span className="muted small">{formatPercent(swapPct)}</span>
        </div>
      )}
    </>
  );
}

function DiskDetail({ samples, name, index, active }: { samples: PerformanceSample[]; name: string; index: number; active: boolean }) {
  const [smart, setSmart] = useState(false);
  const series = useMemo(() => samples.map((s) => findDisk(s, name)), [samples, name]);
  const disk = series.at(-1) as DiskIoSample | undefined;
  const read = series.map((d) => d?.readBps ?? 0);
  const write = series.map((d) => d?.writeBps ?? 0);
  const max = niceCeil(Math.max(1, ...read.slice(-60), ...write.slice(-60)) * 1.15);
  // Espacio libre de los volúmenes montados de este disco.
  const { data: volumes } = usePolling(api.system.disks, 15000, active);
  const ownVolumes = (volumes ?? []).filter((v) => disk?.mounts.includes(v.mountPoint));

  if (!disk) return <p className="muted">El disco ya no está conectado.</p>;
  return (
    <>
      <div className="detail-header">
        <h2>{`Disco ${index} (${disk.name})`}</h2>
        <div className="btn-group">
          <span className="muted">{disk.model}</span>
          <button className="btn btn-small" onClick={() => setSmart(true)} title="Requiere smartmontools y contraseña">
            <HeartPulse size={13} /> Salud S.M.A.R.T.
          </button>
        </div>
      </div>
      {smart && <SmartModal device={disk.name} onClose={() => setSmart(false)} />}
      <p className="muted small">Tiempo activo (% del tiempo con lecturas/escrituras en curso)</p>
      <LineChart series={[{ values: series.map((d) => d?.activePct ?? 0), color: COLORS.disk, fill: true }]} max={100} height={140} label="Tiempo activo" />
      <p className="muted small">Velocidad: lectura (continua) y escritura (discontinua) · escala {formatRate(max)}</p>
      <LineChart
        series={[
          { values: read, color: COLORS.disk, fill: true },
          { values: write, color: COLORS.secondary, dashed: true },
        ]}
        max={max}
        height={110}
        label="Velocidad de disco"
      />
      <div className="stats">
        <Stat label="Tiempo activo" value={formatPercent(disk.activePct)} />
        <Stat label="Lectura" value={formatRate(disk.readBps)} />
        <Stat label="Escritura" value={formatRate(disk.writeBps)} />
        <Stat label="Capacidad" value={formatBytes(disk.sizeBytes)} />
        <Stat label="Tipo" value={disk.kind} />
        <Stat label="Montado en" value={disk.mounts.length ? disk.mounts.join(", ") : "Sin montar"} />
      </div>
      {ownVolumes.length > 0 && (
        <>
          <h3 className="section-title">Volúmenes</h3>
          <div className="volumes">
            {ownVolumes.map((v) => {
              const pct = v.total ? ((v.total - v.available) / v.total) * 100 : 0;
              return (
                <div key={`${v.name}-${v.mountPoint}`} className="volume">
                  <div className="volume-head">
                    <strong className="mono">{v.mountPoint}</strong>
                    <span className="muted small">
                      {v.name} · {v.fileSystem}
                    </span>
                  </div>
                  <Meter value={pct} />
                  <span className="muted small">
                    {formatBytes(v.available)} libres de {formatBytes(v.total)}
                  </span>
                </div>
              );
            })}
          </div>
        </>
      )}
    </>
  );
}

function NetworkDetail({ samples, last }: { samples: PerformanceSample[]; last: PerformanceSample }) {
  const rx = samples.map((s) => s.netRxBps);
  const tx = samples.map((s) => s.netTxBps);
  const max = niceCeil(Math.max(1, ...rx.slice(-60), ...tx.slice(-60)) * 1.15);
  return (
    <>
      <DetailHeader title="Red" right={`escala ${formatBitRate(max)}`} />
      <p className="muted small">Recepción (continua) y envío (discontinua), sin interfaces virtuales de Docker</p>
      <LineChart
        series={[
          { values: rx, color: COLORS.network, fill: true },
          { values: tx, color: COLORS.secondary, dashed: true },
        ]}
        max={max}
        height={200}
        label="Tráfico de red"
      />
      <div className="stats">
        <Stat label="Recibiendo" value={formatBitRate(last.netRxBps)} />
        <Stat label="Enviando" value={formatBitRate(last.netTxBps)} />
      </div>
    </>
  );
}

function GpuDetail({ samples, index }: { samples: PerformanceSample[]; index: number }) {
  const series = useMemo(() => samples.map((s) => findGpu(s, index)), [samples, index]);
  const gpu = series.at(-1);
  if (!gpu) return <p className="muted">La GPU ya no está disponible.</p>;
  const memPct = gpu.memUsed !== null && gpu.memTotal ? (gpu.memUsed / gpu.memTotal) * 100 : null;

  return (
    <>
      <DetailHeader title={`GPU ${gpu.index}`} right={gpu.name} />
      {gpu.utilization === null ? (
        <p className="muted">
          El driver de esta GPU ({gpu.vendor}) no publica su porcentaje de uso. Las NVIDIA (vía NVML) y AMD (amdgpu) sí lo hacen.
        </p>
      ) : (
        <>
          <p className="muted small">% de uso 3D/cómputo</p>
          <LineChart series={[{ values: series.map(gpuPct), color: COLORS.gpu, fill: true }]} max={100} height={170} label="Uso de GPU" />
        </>
      )}
      {memPct !== null && (
        <>
          <p className="muted small">Memoria dedicada (VRAM)</p>
          <LineChart
            series={[{ values: series.map((g) => (g?.memUsed && g.memTotal ? (g.memUsed / g.memTotal) * 100 : 0)), color: COLORS.memory, fill: true }]}
            max={100}
            height={90}
            label="Uso de VRAM"
          />
        </>
      )}
      <div className="stats">
        {gpu.utilization !== null && <Stat label="Uso" value={formatPercent(gpu.utilization)} />}
        {gpu.memUsed !== null && gpu.memTotal !== null && (
          <Stat label="Memoria dedicada" value={`${formatBytes(gpu.memUsed)} / ${formatBytes(gpu.memTotal)}`} />
        )}
        {gpu.temperatureC !== null && <Stat label="Temperatura" value={`${gpu.temperatureC} °C`} />}
        {gpu.powerW !== null && <Stat label="Consumo" value={`${gpu.powerW.toFixed(1)} W`} />}
        {gpu.clockMhz !== null && <Stat label="Reloj gráfico" value={`${gpu.clockMhz} MHz`} />}
        {gpu.encoder !== null && <Stat label="Codificador de vídeo" value={formatPercent(gpu.encoder)} />}
        {gpu.decoder !== null && <Stat label="Decodificador de vídeo" value={formatPercent(gpu.decoder)} />}
        <Stat label="Fabricante" value={gpu.vendor} />
      </div>
    </>
  );
}
