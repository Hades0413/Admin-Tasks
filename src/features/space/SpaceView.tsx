import { HardDrive, Loader2, PieChart, Sparkles } from "lucide-react";
import { useState } from "react";

import { api, type SizedEntry, type SpaceReport } from "../../api";
import { EmptyState, ErrorBanner, Meter, PageHeader } from "../../components/Common";
import { usePolling } from "../../hooks/usePolling";
import { formatBytes } from "../../lib/format";

function SizeList({ title, entries, max }: { title: string; entries: SizedEntry[]; max?: number }) {
  if (!entries.length) return null;
  const top = entries[0]?.sizeBytes || 1;
  return (
    <div className="card">
      <h3>{title}</h3>
      <ul className="version-list">
        {entries.slice(0, max ?? entries.length).map((e) => (
          <li key={e.path}>
            <div className="version-main">
              <strong className="ellipsis" title={e.path}>
                {e.label}
              </strong>
              <span className="mono small">{formatBytes(e.sizeBytes)}</span>
            </div>
            <Meter value={(e.sizeBytes / top) * 100} tone="ok" />
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Qué ocupa el disco. Solo mide: limpiar está en Mantenimiento. */
export function SpaceView({ active, onOpenMaintenance }: { active: boolean; onOpenMaintenance: () => void }) {
  const { data: disks } = usePolling(api.system.disks, 60_000, active);
  const [report, setReport] = useState<SpaceReport | null>(null);
  const [analyzing, setAnalyzing] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const analyze = async () => {
    setAnalyzing(true);
    setError(null);
    try {
      setReport(await api.space.analyze());
    } catch (err) {
      setError(err);
    } finally {
      setAnalyzing(false);
    }
  };

  return (
    <section className="view">
      <PageHeader title="Espacio en disco" subtitle="Qué ocupa tu disco y qué puedes borrar sin riesgo">
        <button className="btn" onClick={onOpenMaintenance}>
          <Sparkles size={15} /> Limpiar (Mantenimiento)
        </button>
        <button className="btn btn-primary" onClick={() => void analyze()} disabled={analyzing}>
          {analyzing ? <Loader2 size={15} className="spin" /> : <PieChart size={15} />} {report ? "Volver a analizar" : "Analizar"}
        </button>
      </PageHeader>

      <div className="card">
        <h3>
          <HardDrive size={16} /> Discos
        </h3>
        <ul className="version-list">
          {(disks ?? [])
            .filter((d) => d.total > 0)
            .map((d) => {
              const used = d.total - d.available;
              return (
                <li key={d.mountPoint}>
                  <div className="version-main">
                    <strong>{d.mountPoint}</strong>
                    <span className="mono small">
                      {formatBytes(used)} de {formatBytes(d.total)} · {formatBytes(d.available)} libres
                    </span>
                  </div>
                  <Meter value={(used / d.total) * 100} />
                </li>
              );
            })}
        </ul>
      </div>

      <ErrorBanner error={error} />
      {!report && !analyzing && <EmptyState icon={<PieChart size={28} />} title="Analiza qué ocupa tu carpeta personal">
          <p>Verás las carpetas más grandes y lo que puedes borrar sin riesgo. No se borra nada sin tu confirmación.</p>
        </EmptyState>}
      {analyzing && !report && (
        <EmptyState icon={<Loader2 size={28} className="spin" />} title="Midiendo…">
          <p>Recorrer la carpeta personal puede tardar un poco.</p>
        </EmptyState>
      )}

      {report && (
        <div className="settings-grid">
          <SizeList title="Tu carpeta personal" entries={report.home} max={15} />
          <SizeList title="Grandes consumidores" entries={report.known} />
          <SizeList title="Juegos de Steam" entries={report.games} />
          <SizeList title="Archivos de más de 500 MB" entries={report.bigFiles} />
        </div>
      )}
    </section>
  );
}
