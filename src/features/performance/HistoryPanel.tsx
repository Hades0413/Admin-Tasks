import { api, type HistoryPoint, type HistoryRange } from "../../api";
import { EmptyState, ErrorBanner, Loading } from "../../components/Common";
import { LineChart, niceCeil } from "../../components/LineChart";
import { usePolling } from "../../hooks/usePolling";
import { formatBitRate, formatPercent, formatRate } from "../../lib/format";
import { History } from "lucide-react";

const LABEL: Record<HistoryRange, string> = { "1h": "última hora", "24h": "últimas 24 horas", "7d": "últimos 7 días", "30d": "últimos 30 días" };

function axisLabel(ts: number, range: HistoryRange): string {
  const d = new Date(ts * 1000);
  return range === "1h" || range === "24h"
    ? d.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString("es", { day: "2-digit", month: "short" });
}

function avg(values: number[]): number {
  return values.length ? values.reduce((a, b) => a + b, 0) / values.length : 0;
}

/** Métricas agregadas guardadas por el muestreador (media por minuto). */
export function HistoryPanel({ range, active }: { range: HistoryRange; active: boolean }) {
  const { data, error, loading } = usePolling(() => api.history.get(range), 60_000, active);
  const points: HistoryPoint[] = data ?? [];

  if (loading && !data) return <Loading />;
  if (error) return <ErrorBanner error={error} />;
  if (points.length < 2) {
    return (
      <EmptyState icon={<History size={30} />} title="Todavía no hay suficiente historial">
        <p>Se guarda una media por minuto mientras la app está abierta (también en la bandeja).</p>
      </EmptyState>
    );
  }

  const first = points[0]!;
  const last = points.at(-1)!;
  const n = points.length;
  const cpu = points.map((p) => p.cpu);
  const mem = points.map((p) => p.mem);
  const rx = points.map((p) => p.netRx);
  const tx = points.map((p) => p.netTx);
  const dr = points.map((p) => p.diskRead);
  const dw = points.map((p) => p.diskWrite);
  const gpu = points.map((p) => p.gpu ?? 0);
  const hasGpu = points.some((p) => p.gpu !== null);
  const netMax = niceCeil(Math.max(1, ...rx, ...tx) * 1.1);
  const diskMax = niceCeil(Math.max(1, ...dr, ...dw) * 1.1);

  const Block = ({ title, right, children }: { title: string; right: string; children: React.ReactNode }) => (
    <div className="history-block">
      <div className="detail-header">
        <h3>{title}</h3>
        <span className="muted small">{right}</span>
      </div>
      {children}
      <div className="axis">
        <span>{axisLabel(first.ts, range)}</span>
        <span>{axisLabel(last.ts, range)}</span>
      </div>
    </div>
  );

  return (
    <div className="card history">
      <p className="muted small">Medias de la {LABEL[range]} · {n} puntos</p>
      <Block title="CPU" right={`media ${formatPercent(avg(cpu))} · pico ${formatPercent(Math.max(...cpu))}`}>
        <LineChart series={[{ values: cpu, color: "var(--c-cpu)", fill: true }]} max={100} points={n} height={110} />
      </Block>
      <Block title="Memoria" right={`media ${formatPercent(avg(mem))} · pico ${formatPercent(Math.max(...mem))}`}>
        <LineChart series={[{ values: mem, color: "var(--c-mem)", fill: true }]} max={100} points={n} height={110} />
      </Block>
      <Block title="Disco" right={`pico lectura ${formatRate(Math.max(...dr))} · escritura ${formatRate(Math.max(...dw))}`}>
        <LineChart
          series={[
            { values: dr, color: "var(--c-disk)", fill: true },
            { values: dw, color: "var(--c-secondary)", dashed: true },
          ]}
          max={diskMax}
          points={n}
          height={110}
        />
      </Block>
      <Block title="Red" right={`pico ↓ ${formatBitRate(Math.max(...rx))} · ↑ ${formatBitRate(Math.max(...tx))}`}>
        <LineChart
          series={[
            { values: rx, color: "var(--c-net)", fill: true },
            { values: tx, color: "var(--c-secondary)", dashed: true },
          ]}
          max={netMax}
          points={n}
          height={110}
        />
      </Block>
      {hasGpu && (
        <Block title="GPU" right={`media ${formatPercent(avg(gpu))} · temp. máx. ${Math.max(...points.map((p) => p.gpuTemp ?? 0))} °C`}>
          <LineChart series={[{ values: gpu, color: "var(--c-gpu)", fill: true }]} max={100} points={n} height={110} />
        </Block>
      )}
    </div>
  );
}
