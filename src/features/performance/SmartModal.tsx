import { HeartPulse } from "lucide-react";
import { useEffect, useState } from "react";

import { api, ApiError, errorMessage, type SmartSummary } from "../../api";
import { Loading } from "../../components/Common";
import { Modal } from "../../components/Modal";
import { formatBytes } from "../../lib/format";

const VERDICT = {
  good: ["pill-ok", "Saludable"],
  warning: ["pill-warn", "Vigilar"],
  bad: ["pill-bad", "En riesgo: haz copia de seguridad"],
  unknown: ["pill-muted", "Sin datos suficientes"],
} as const;

export function SmartModal({ device, onClose }: { device: string; onClose: () => void }) {
  const [data, setData] = useState<SmartSummary | null>(null);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    api.maintenance.smart(device).then(setData, setError);
  }, [device]);

  const row = (label: string, value: string | number | null | undefined) =>
    value === null || value === undefined ? null : (
      <div className="stat">
        <span className="muted small">{label}</span>
        <strong>{value}</strong>
      </div>
    );

  return (
    <Modal open title={<><HeartPulse size={18} /> Salud S.M.A.R.T. · {device}</>} onClose={onClose}>
      {error ? (
        <p className="warn-text">
          {error instanceof ApiError && error.kind === "authRejected" ? "Autorización cancelada." : errorMessage(error)}
        </p>
      ) : !data ? (
        <Loading label="Leyendo el disco (pide contraseña)…" />
      ) : (
        <>
          <p>
            <span className={`pill ${VERDICT[data.verdict][0]}`}>{VERDICT[data.verdict][1]}</span> {data.model && <span className="muted">{data.model}</span>}
          </p>
          <div className="stats">
            {row("Autodiagnóstico", data.passed === null ? null : data.passed ? "Correcto" : "FALLO")}
            {row("Temperatura", data.temperatureC !== null ? `${data.temperatureC} °C` : null)}
            {row("Horas encendido", data.powerOnHours?.toLocaleString("es"))}
            {row("Encendidos", data.powerCycles?.toLocaleString("es"))}
            {row("Desgaste (SSD)", data.percentageUsed !== null ? `${data.percentageUsed} %` : null)}
            {row("Reserva disponible", data.availableSpare !== null ? `${data.availableSpare} %` : null)}
            {row("Datos escritos", data.dataWrittenBytes !== null ? formatBytes(data.dataWrittenBytes) : null)}
            {row("Sectores reasignados", data.reallocatedSectors)}
            {row("Sectores pendientes", data.pendingSectors)}
            {row("Sectores ilegibles", data.uncorrectableSectors)}
            {row("Errores de medio", data.mediaErrors)}
          </div>
          {data.warnings.length > 0 && (
            <ul className="details">
              {data.warnings.map((w) => (
                <li key={w} className="warn-text">
                  {w}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </Modal>
  );
}
