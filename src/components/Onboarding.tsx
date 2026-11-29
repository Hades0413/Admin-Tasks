import { Bot, FolderGit2, HardDrive, Sparkles, UserRound, Wrench } from "lucide-react";
import { useState } from "react";

import { api, errorMessage } from "../api";
import { getUiMode, setOnboarded, setUiMode, type UiMode } from "../lib/prefs";
import { Modal } from "./Modal";
import { Switch } from "./Switch";
import { useToast } from "./Toast";

/** Asistente de primer uso: modo de interfaz, carpetas de proyectos y siguientes pasos. */
export function Onboarding({ open, onDone, onOpen }: { open: boolean; onDone: (mode: UiMode) => void; onOpen: (view: "ai" | "disks" | "settings") => void }) {
  const toast = useToast();
  const [step, setStep] = useState(0);
  const [mode, setMode] = useState<UiMode>(getUiMode());
  const [roots, setRoots] = useState("");
  const [autostart, setAutostart] = useState(true);

  const finish = async (goTo?: "ai" | "disks" | "settings") => {
    setUiMode(mode);
    const extra = roots
      .split(/[\n,]/)
      .map((r) => r.trim())
      .filter((r) => r.startsWith("/") || r.startsWith("~"));
    if (extra.length) {
      try {
        const s = await api.settings.get();
        await api.settings.save({ ...s, project_roots: [...new Set([...s.project_roots, ...extra])] });
      } catch (err) {
        toast.push("error", "No se pudieron guardar las carpetas", errorMessage(err));
      }
    }
    await api.settings.setAppAutostart(autostart).catch(() => undefined);
    setOnboarded();
    onDone(mode);
    if (goTo) onOpen(goTo);
  };

  const steps = [
    {
      title: "¿Cómo quieres usar Admin Tasks?",
      body: (
        <div className="onboarding-choices">
          <button className={`choice ${mode === "simple" ? "is-active" : ""}`} onClick={() => setMode("simple")}>
            <UserRound size={22} />
            <strong>Sencillo</strong>
            <span className="muted small">Lo esencial: inicio, asistente IA, actualizaciones, instalar apps, discos y modos.</span>
          </button>
          <button className={`choice ${mode === "advanced" ? "is-active" : ""}`} onClick={() => setMode("advanced")}>
            <Wrench size={22} />
            <strong>Avanzado</strong>
            <span className="muted small">Todo: servicios, contenedores, versiones, proyectos, auditorías, usuarios…</span>
          </button>
          <div className="onboarding-autostart">
            <Switch checked={autostart} onChange={setAutostart} label="Abrir al iniciar el sistema (en la bandeja: vigila discos, copias y actualizaciones, y te avisa)" />
          </div>
        </div>
      ),
    },
    {
      title: "Tus proyectos",
      body: (
        <>
          <p className="muted small">
            <FolderGit2 size={13} /> Ya se buscan en ~/Proyectos, ~/projects, ~/dev, ~/code… ¿Tienes proyectos en otro sitio (p. ej. un disco aparte)? Opcional.
          </p>
          <textarea className="input" rows={3} value={roots} placeholder={"/media/tu-disco/proyectos\n~/trabajo"} onChange={(e) => setRoots(e.target.value)} style={{ width: "100%" }} />
        </>
      ),
    },
    {
      title: "Listo",
      body: (
        <ul className="version-list">
          <li>
            <div className="version-main">
              <Bot size={15} /> <strong>Asistente IA</strong>
            </div>
            <div className="muted small">Configura tu proveedor (Claude, ChatGPT, Gemini u Ollama local) para instalar cosas de forma limpia.</div>
            <div className="version-actions">
              <button className="btn btn-small" onClick={() => void finish("ai")}>
                Configurar
              </button>
            </div>
          </li>
          <li>
            <div className="version-main">
              <HardDrive size={15} /> <strong>Discos</strong>
            </div>
            <div className="muted small">¿Tienes discos de datos? Actívalos para que se monten solos al encender.</div>
            <div className="version-actions">
              <button className="btn btn-small" onClick={() => void finish("disks")}>
                Ver discos
              </button>
            </div>
          </li>
        </ul>
      ),
    },
  ];
  const current = steps[step]!;
  const last = step === steps.length - 1;

  return (
    <Modal
      open={open}
      title={
        <>
          <Sparkles size={16} /> {current.title}
        </>
      }
      onClose={() => void finish()}
      footer={
        <div className="btn-group">
          {step > 0 && (
            <button className="btn" onClick={() => setStep((s) => s - 1)}>
              Atrás
            </button>
          )}
          <button className="btn btn-primary" onClick={() => (last ? void finish() : setStep((s) => s + 1))}>
            {last ? "Empezar" : "Siguiente"}
          </button>
        </div>
      }
    >
      <p className="muted small">
        Paso {step + 1} de {steps.length}
      </p>
      {current.body}
    </Modal>
  );
}
