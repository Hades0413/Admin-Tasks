import { CheckCircle2, Download, Loader2, RefreshCw, ShieldAlert } from "lucide-react";
import { useEffect, useState } from "react";

import { api, ApiError, errorMessage, type UpdateSource } from "../../api";
import { EmptyState, PageHeader } from "../../components/Common";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { RestorePointCard } from "./RestorePointCard";

/** Centro de actualizaciones: apt, Flatpak, Snap, mise, rustup y firmware. */
export function UpdatesView({ active }: { active: boolean }) {
  const toast = useToast();
  const [sources, setSources] = useState<UpdateSource[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [output, setOutput] = useState<{ title: string; text: string } | null>(null);

  // Al abrir: el último resultado si es reciente (sin coste); «Comprobar» fuerza uno nuevo.
  const check = async (maxAgeSecs = 0) => {
    setChecking(true);
    try {
      setSources(await api.updates.check(maxAgeSecs));
    } catch (err) {
      toast.push("error", "No se pudo comprobar", errorMessage(err));
    } finally {
      setChecking(false);
    }
  };

  const update = async (s: UpdateSource) => {
    setBusy(s.id);
    try {
      // apt va por la tarea cerrada del ayudante (pide contraseña con polkit)
      const r = s.id === "apt" ? await api.updates.systemUpdate() : await api.updates.run(s.id);
      toast.push(r.ok ? "success" : "error", r.ok ? `${s.name}: ${r.message}` : `${s.name}: error`, r.ok ? undefined : r.message);
      if (!r.ok && r.output) setOutput({ title: s.name, text: r.output });
      await check();
    } catch (err) {
      notifyError(toast, err, `${s.name}: error`);
    } finally {
      setBusy(null);
    }
  };

  useEffect(() => {
    if (active && sources === null && !checking) void check(1800);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  const total = (sources ?? []).reduce((a, s) => a + s.items.length, 0);

  // Uno tras otro: apt primero (el sistema), luego el resto. Se detiene si cancelas la contraseña.
  const updateAll = async () => {
    const pending = (sources ?? []).filter((s) => s.canUpdate && s.items.length > 0);
    setBusy("all");
    let failed = 0;
    for (const s of pending) {
      try {
        const r = s.id === "apt" ? await api.updates.systemUpdate() : await api.updates.run(s.id);
        if (!r.ok) failed++;
      } catch (err) {
        if (err instanceof ApiError && err.kind === "authRejected") {
          toast.push("info", "Cancelado");
          setBusy(null);
          return;
        }
        failed++;
      }
    }
    setBusy(null);
    toast.push(failed ? "error" : "success", failed ? `${failed} origen(es) fallaron` : "Todo actualizado");
    await check();
  };

  return (
    <section className="view">
      <PageHeader title="Actualizaciones" subtitle="Todo lo que se puede actualizar en tu equipo, en un solo sitio">
        {total > 0 && (
          <button className="btn" onClick={() => void updateAll()} disabled={busy !== null}>
            {busy === "all" ? <Loader2 size={15} className="spin" /> : <Download size={15} />} Actualizar todo
          </button>
        )}
        <button className="btn btn-primary" onClick={() => void check(0)} disabled={checking}>
          {checking ? <Loader2 size={15} className="spin" /> : <RefreshCw size={15} />} {sources ? "Volver a buscar" : "Buscar actualizaciones"}
        </button>
      </PageHeader>

      <RestorePointCard active={active} />

      {!sources && !checking && <EmptyState icon={<Download size={28} />} title="Aún no se ha comprobado">
          <p>Pulsa «Buscar actualizaciones» para revisar el sistema, Flatpak, Snap, lenguajes y firmware a la vez.</p>
        </EmptyState>}
      {checking && !sources && <EmptyState icon={<Loader2 size={28} className="spin" />} title="Buscando actualizaciones…" />}

      {sources && (
        <>
          {total === 0 && (
            <p className="ok-text">
              <CheckCircle2 size={15} /> Todo está al día.
            </p>
          )}
          {/* Lo que está al día cabe en una línea; las tarjetas, solo para lo pendiente o con error. */}
          {sources.some((s) => !s.error && s.items.length === 0) && (
            <p className="updates-ok small">
              <CheckCircle2 size={14} aria-hidden /> Al día:{" "}
              {sources
                .filter((s) => !s.error && s.items.length === 0)
                .map((s) => s.name)
                .join(", ")}
            </p>
          )}
          <div className="tool-grid">
            {sources.filter((s) => s.error || s.items.length > 0).map((s) => (
              <article key={s.id} className="tool-card">
                <header>
                  <div>
                    <h3>{s.name}</h3>
                    <span className="muted small">{s.error ? "No se pudo consultar" : `${s.items.length} pendiente${s.items.length === 1 ? "" : "s"}`}</span>
                  </div>
                  {s.canUpdate && s.items.length > 0 && (
                    <button className="btn btn-small btn-primary" disabled={busy !== null} onClick={() => void update(s)} title={s.needsAuth ? "Pide contraseña" : undefined}>
                      {busy === s.id ? <Loader2 size={13} className="spin" /> : <Download size={13} />} Actualizar
                    </button>
                  )}
                </header>
                {s.error && <p className="warn-text small">{s.error}</p>}
                {s.items.length > 0 && (
                  <ul className="version-list">
                    {s.items.slice(0, 40).map((i) => (
                      <li key={i.name}>
                        <div className="version-main">
                          <strong>{i.name}</strong>
                          {i.security && (
                            <span className="pill pill-bad">
                              <ShieldAlert size={11} /> seguridad
                            </span>
                          )}
                        </div>
                        <div className="mono small muted">
                          {i.current ? `${i.current} → ` : ""}
                          {i.available}
                        </div>
                      </li>
                    ))}
                    {s.items.length > 40 && <li className="muted small">…y {s.items.length - 40} más</li>}
                  </ul>
                )}
                {s.id === "firmware" && s.items.length > 0 && <p className="muted small">Instálalo con la app «Actualizador de firmware».</p>}
                {s.id === "mise" && s.items.length > 0 && <p className="muted small">Actualiza dentro de la versión fijada en tu configuración (no salta de versión mayor).</p>}
              </article>
            ))}
          </div>
        </>
      )}

      <Modal open={output !== null} title={output?.title ?? ""} onClose={() => setOutput(null)} size="lg">
        <pre className="log-box small-box">{output?.text}</pre>
      </Modal>
    </section>
  );
}
