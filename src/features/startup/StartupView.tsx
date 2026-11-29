import { RotateCcw } from "lucide-react";
import { useMemo, useState } from "react";

import { api, errorMessage, type StartupApp } from "../../api";
import { ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { Switch } from "../../components/Switch";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const ORIGIN: Record<StartupApp["origin"], string> = {
  system: "Sistema",
  user: "Tuya",
  override: "Sistema (modificada)",
};

export function StartupView({ active }: { active: boolean }) {
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.startup.list, 15000, active);
  const { data: selfAutostart, mutate: setSelf } = usePolling(api.settings.appAutostart, null);
  const [showSystem, setShowSystem] = useState(false);

  const apps = useMemo(() => (data ?? []).filter((a) => showSystem || (!a.systemComponent && !a.otherDesktop)), [data, showSystem]);
  const enabledCount = apps.filter((a) => a.enabled).length;

  const toggle = async (app: StartupApp, enabled: boolean) => {
    try {
      await api.startup.set(app.file, enabled);
      toast.push("success", `${app.name}: ${enabled ? "arrancará" : "no arrancará"} al iniciar sesión`);
      await refresh();
    } catch (err) {
      toast.push("error", "No se pudo cambiar", errorMessage(err));
    }
  };

  const reset = async (app: StartupApp) => {
    try {
      await api.startup.reset(app.file);
      toast.push("success", `${app.name} restablecida`);
      await refresh();
    } catch (err) {
      toast.push("error", "No se pudo restablecer", errorMessage(err));
    }
  };

  const toggleSelf = async (enabled: boolean) => {
    try {
      await api.settings.setAppAutostart(enabled);
      setSelf(() => enabled);
    } catch (err) {
      toast.push("error", "No se pudo cambiar", errorMessage(err));
    }
  };

  return (
    <section className="view">
      <PageHeader title="Apps al iniciar" subtitle={`Programas que se abren solos al entrar en tu sesión (${enabledCount} de ${apps.length} activados)`}>
        <Switch checked={showSystem} onChange={setShowSystem} label="Mostrar componentes del sistema" />
      </PageHeader>

      <div className="card inline-card">
        <Switch checked={!!selfAutostart} onChange={(v) => void toggleSelf(v)} label="Iniciar Admin Tasks con la sesión (en la bandeja, para recibir alertas)" />
      </div>

      <p className="hint">
        Las entradas del sistema no se modifican: se crea una copia en ~/.config/autostart, igual que hace GNOME Tweaks. «Restablecer» vuelve al comportamiento original.
      </p>
      <ErrorBanner error={error} />
      {loading && !data ? (
        <Loading />
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Aplicación</th>
                <th>Origen</th>
                <th>Ahora</th>
                <th className="num">Al iniciar sesión</th>
              </tr>
            </thead>
            <tbody>
              {apps.map((a) => (
                <tr key={a.file} className={a.enabled ? undefined : "is-dim"}>
                  <td>
                    <strong>{a.name}</strong>
                    {a.systemComponent && <span className="tag">componente</span>}
                    {a.otherDesktop && <span className="tag">otro escritorio</span>}
                    <div className="muted small ellipsis" title={a.exec}>
                      {a.comment || a.exec}
                    </div>
                  </td>
                  <td className="small">{ORIGIN[a.origin]}</td>
                  <td>{a.running ? <span className="pill pill-ok">En ejecución</span> : <span className="pill pill-muted">No</span>}</td>
                  <td className="num">
                    <div className="btn-group end">
                      {a.origin === "override" && (
                        <button className="icon-btn" title="Restablecer valor del sistema" aria-label="Restablecer valor del sistema" onClick={() => void reset(a)}>
                          <RotateCcw size={15} />
                        </button>
                      )}
                      <Switch checked={a.enabled} onChange={(v) => void toggle(a, v)} label={a.enabled ? "Sí" : "No"} />
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
