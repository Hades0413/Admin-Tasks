import { memo } from "react";

export interface Series {
  values: readonly number[];
  color: string;
  /** Rellenar el área bajo la curva. */
  fill?: boolean;
  dashed?: boolean;
}

interface Props {
  series: readonly Series[];
  /** Máximo del eje Y; si se omite se calcula a partir de los datos. */
  max?: number;
  /** Número de puntos visibles (ventana deslizante). */
  points?: number;
  height?: number;
  grid?: boolean;
  label?: string;
}

const W = 600;

/** Gráfica de líneas en SVG puro: sin dependencias, escalable y barata de pintar. */
export const LineChart = memo(function LineChart({ series, max, points = 60, height = 160, grid = true, label }: Props) {
  const dataMax = Math.max(1, ...series.flatMap((s) => s.values.slice(-points)));
  const yMax = max ?? niceCeil(dataMax * 1.15);
  const step = W / Math.max(1, points - 1);

  const toPath = (values: readonly number[]) => {
    const tail = values.slice(-points);
    const offset = points - tail.length;
    return tail
      .map((v, i) => {
        const x = (offset + i) * step;
        const y = height - (Math.min(v, yMax) / yMax) * height;
        return `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  };

  return (
    <svg
      className="chart"
      viewBox={`0 0 ${W} ${height}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={label}
      style={{ height }}
    >
      {grid &&
        Array.from({ length: 9 }, (_, i) => (
          <line key={`v${i}`} x1={(i + 1) * (W / 10)} x2={(i + 1) * (W / 10)} y1={0} y2={height} className="chart-grid" />
        ))}
      {grid &&
        [0.25, 0.5, 0.75].map((f) => <line key={`h${f}`} x1={0} x2={W} y1={height * f} y2={height * f} className="chart-grid" />)}
      {series.map((s, idx) => {
        const d = toPath(s.values);
        if (!d) return null;
        const tailLen = Math.min(points, s.values.length);
        const startX = (points - tailLen) * step;
        return (
          <g key={idx}>
            {/* Relleno sólido translúcido: mucho más barato de pintar que un degradado. */}
            {s.fill && <path d={`${d} L${W},${height} L${startX},${height} Z`} fill={s.color} fillOpacity={0.14} />}
            <path
              d={d}
              fill="none"
              stroke={s.color}
              strokeWidth={1.6}
              strokeDasharray={s.dashed ? "4 3" : undefined}
              vectorEffect="non-scaling-stroke"
              strokeLinejoin="round"
            />
          </g>
        );
      })}
    </svg>
  );
});

/** Redondea hacia arriba a 1, 2 o 5 × 10^n para un eje legible. */
export function niceCeil(value: number): number {
  if (value <= 0) return 1;
  const exp = 10 ** Math.floor(Math.log10(value));
  const f = value / exp;
  return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * exp;
}
