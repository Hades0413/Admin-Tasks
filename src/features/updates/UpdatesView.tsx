import { CheckCircle2, Download, Loader2, RefreshCw, ShieldAlert } from "lucide-react";
import { useEffect, useState } from "react";

import { api, ApiError, errorMessage, type TaskReport, type UpdateItem, type UpdateSource } from "../../api";
import { EmptyState, PageHeader } from "../../components/Common";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { RestorePointCard } from "./RestorePointCard";

/** Apps .deb que se pueden instalar solas (las que tienen suma oficial). */
const installable = (s: UpdateSource | undefined): UpdateItem[] => (s?.items ?? []).filter((i) => !i.note);

/** Centro de actualizaciones: apt, Flatpak, Snap, mise, rustup, firmware y apps .deb. */
export function UpdatesView({ active }: { active: boolean }) {
  const toast = useToast();
  const [sources, setSources] = useState<UpdateSource[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [output, setOutput] = useState<{ title: string; text: string } | null>(null);
  /** Apps .deb marcadas para actualizar (por defecto, todas las que se pueden). */
  const [debSel, setDebSel] = useState<Set<string>>(new Set());
  const debSource = sources?.find((s) => s.id === "deb");
  useEffect(() => {
    setDebSel(new Set(installable(debSource).map((i) => i.name)));
  }, [debSource]);

  /** Descarga, verifica e instala las apps .deb elegidas. Devuelve cuántas fallaron. */
  const runDebs = async (packages: string[]): Promise<number> => {
    const reports: TaskReport[] = await api.updates.debs(packages);
    const bad = reports.filter((r) => !r.ok);
    const good = reports.filter((r) => r.ok);
    if (good.length) toast.push("success", good.map((r) => r.message).join(" · "));
    for (const r of bad) toast.push("error", "Apps .deb: no se actualizó", r.message);
    const withOutput = bad.find((r) => r.output);
    if (withOutput) setOutput({ title: "Apps .deb", text: withOutput.output });
    if (good.some((r) => r.message.startsWith("Admin Tasks"))) {
      toast.push("info", "Admin Tasks actualizado", "Cierra la app desde la bandeja (Salir) y ábrela de nuevo para usar la nueva versión.");
    }
    return bad.length;
  };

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
      if (s.id === "deb") {
        await runDebs([...debSel]);
        await check();
        return;
      }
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
        if (s.id === "deb") {
          const pkgs = installable(s).map((i) => i.name);
          if (pkgs.length) failed += (await runDebs(pkgs)) > 0 ? 1 : 0;
          continue;
        }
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
          <p>Pulsa «Buscar actualizaciones» para revisar el sistema, Flatpak, Snap, lenguajes, firmware y tus apps .deb a la vez.</p>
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
                    <button
                      className="btn btn-small btn-primary"
                      disabled={busy !== null || (s.id === "deb" && debSel.size === 0)}
                      onClick={() => void update(s)}
                      title={s.needsAuth ? "Pide contraseña" : undefined}
                    >
                      {busy === s.id ? <Loader2 size={13} className="spin" /> : <Download size={13} />} Actualizar
                      {s.id === "deb" && installable(s).length > 1 ? ` (${debSel.size})` : ""}
                    </button>
                  )}
                </header>
                {s.error && <p className="warn-text small">{s.error}</p>}
                {s.items.length > 0 && (
                  <ul className="version-list">
                    {s.items.slice(0, 40).map((i) => (
                      <li key={i.name}>
                        <div className="version-main">
                          {s.id === "deb" && (
                            <input
                              type="checkbox"
                              aria-label={`Actualizar ${i.label ?? i.name}`}
                              checked={debSel.has(i.name)}
                              disabled={i.note !== null || busy !== null}
                              onChange={(e) =>
                                setDebSel((prev) => {
                                  const next = new Set(prev);
                                  if (e.target.checked) next.add(i.name);
                                  else next.delete(i.name);
                                  return next;
                                })
                              }
                            />
                          )}
                          <strong>{i.label ?? i.name}</strong>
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
                        {i.note && <div className="warn-text small">{i.note}</div>}
                      </li>
                    ))}
                    {s.items.length > 40 && <li className="muted small">…y {s.items.length - 40} más</li>}
                  </ul>
                )}
                {s.id === "firmware" && s.items.length > 0 && <p className="muted small">Instálalo con la app «Actualizador de firmware».</p>}
                {s.id === "deb" && s.items.length > 0 && (
                  <p className="muted small">Se descargan de la web oficial de cada app, se comprueba su suma de verificación y se borran tras instalarlas.</p>
                )}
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
