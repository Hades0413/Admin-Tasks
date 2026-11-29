import { CheckCircle2, Download, Loader2, Sparkles } from "lucide-react";
import { useMemo, useState } from "react";

import { api, type RecommendedTool } from "../../api";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

/** Herramientas recomendadas: catálogo cerrado, fuentes oficiales, un clic. */
export function RecommendedTools({ active }: { active: boolean }) {
  const toast = useToast();
  const { data: tools, refresh } = usePolling(api.tools.list, null, active);
  const [busy, setBusy] = useState<string | null>(null);
  const [showInstalled, setShowInstalled] = useState(false);

  const groups = useMemo(() => {
    const m = new Map<string, RecommendedTool[]>();
    for (const t of tools ?? []) {
      if (t.installed && !showInstalled) continue;
      m.set(t.group, [...(m.get(t.group) ?? []), t]);
    }
    return [...m.entries()];
  }, [tools, showInstalled]);

  const install = async (t: RecommendedTool) => {
    setBusy(t.id);
    try {
      const r = await api.tools.install(t.id);
      toast.push(r.ok ? "success" : "error", r.ok ? `${t.name} instalado` : `${t.name}: no se pudo instalar`, r.ok ? undefined : r.message);
      await refresh();
    } catch (err) {
      notifyError(toast, err, `${t.name}: error`);
    } finally {
      setBusy(null);
    }
  };

  if (!tools) return null;
  const missing = tools.filter((t) => !t.installed).length;

  return (
    <article className="card recommended">
      <header className="row-between">
        <div>
          <h3>
            <Sparkles size={16} /> Herramientas recomendadas
          </h3>
          <span className="muted small">
            {missing === 0 ? "Tienes todas instaladas" : `${missing} sin instalar`} · repositorios de Ubuntu o Flathub verificado
          </span>
        </div>
        <button className="btn btn-small" onClick={() => setShowInstalled((v) => !v)}>
          {showInstalled ? "Ocultar instaladas" : "Ver también instaladas"}
        </button>
      </header>
      {groups.map(([group, list]) => (
        <section key={group}>
          <h4 className="muted small">{group}</h4>
          <ul className="version-list">
            {list.map((t) => (
              <li key={t.id}>
                <div className="version-main">
                  <strong>{t.name}</strong>
                  <span className="pill">{t.source === "apt" ? "Ubuntu" : "Flathub"}</span>
                </div>
                <div className="muted small">{t.why}</div>
                <div className="version-actions">
                  {t.installed ? (
                    <span className="ok-text small">
                      <CheckCircle2 size={13} /> Instalada
                    </span>
                  ) : (
                    <button className="btn btn-small" disabled={busy !== null} onClick={() => void install(t)} title={t.source === "apt" ? "Pide contraseña" : undefined}>
                      {busy === t.id ? <Loader2 size={13} className="spin" /> : <Download size={13} />} Instalar
                    </button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </article>
  );
}
