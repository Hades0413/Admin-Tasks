import { Bot, Check, CheckCircle2, Copy, KeyRound, Loader2, Play, RefreshCw, Send, ShieldAlert, Trash2, XCircle } from "lucide-react";
import { useEffect, useState } from "react";

import { api, errorMessage, type AiAnswer, type Settings, type TaskReport, type ValidatedStep } from "../../api";
import { ASK_AI_EVENT, takePendingQuestion } from "../../lib/askAi";
import { ErrorBanner, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const PROVIDERS: { id: string; name: string; keyUrl?: string; needsKey: boolean }[] = [
  { id: "anthropic", name: "Claude (Anthropic)", keyUrl: "console.anthropic.com", needsKey: true },
  { id: "openai", name: "ChatGPT (OpenAI)", keyUrl: "platform.openai.com/api-keys", needsKey: true },
  { id: "gemini", name: "Gemini (Google)", keyUrl: "aistudio.google.com/apikey", needsKey: true },
  { id: "ollama", name: "Ollama (local, gratis y privado)", needsKey: false },
];

type ModelField = "anthropic_model" | "openai_model" | "gemini_model" | "ollama_model";
const MODEL_FIELDS: Record<string, ModelField> = {
  anthropic: "anthropic_model",
  openai: "openai_model",
  gemini: "gemini_model",
  ollama: "ollama_model",
};
const modelField = (provider: string): ModelField => MODEL_FIELDS[provider] ?? "anthropic_model";

/** Sugerencias sin consultar la cuenta (solo modelos que sabemos que existen). */
const SUGGESTED: Record<string, string[]> = {
  anthropic: ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"],
};

const ACTION_LABEL: Record<string, string> = {
  apt_install: "apt (Ubuntu)",
  flatpak_install: "Flatpak",
  mise_use: "mise",
  manual: "Manual",
};

const EXAMPLES = ["Quiero programar en Go para un proyecto nuevo", "Necesito un cliente de PostgreSQL con interfaz gráfica", "Instala Figma o una alternativa", "Quiero PostgreSQL 17 para desarrollo"];

/** Asistente de instalación: la IA propone un plan; Admin Tasks lo valida y ejecuta solo lo aprobado. */
export function AiView({ active }: { active: boolean }) {
  const toast = useToast();
  const { data: settings, mutate: setSettings, refresh: refreshSettings } = usePolling(api.settings.get, null, active);
  const { data: status, refresh: refreshStatus } = usePolling(api.ai.status, null, active);
  const [prompt, setPrompt] = useState("");
  const [asking, setAsking] = useState(false);
  const [answer, setAnswer] = useState<AiAnswer | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [confirming, setConfirming] = useState(false);
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState<TaskReport[] | null>(null);
  const [showSetup, setShowSetup] = useState(false);
  // Pregunta enviada desde otra pestaña («Explicar con IA»).
  useEffect(() => {
    const q = takePendingQuestion();
    if (q) setPrompt(q);
    const onAsk = (e: Event) => {
      setPrompt((e as CustomEvent<string>).detail);
      takePendingQuestion();
    };
    window.addEventListener(ASK_AI_EVENT, onAsk);
    return () => window.removeEventListener(ASK_AI_EVENT, onAsk);
  }, []);

  const ai = settings?.ai;
  const configured = (status?.configured ?? []) as string[];
  const ready = !!ai && configured.includes(ai.provider) && !!ai[modelField(ai.provider)];

  useEffect(() => {
    if (status && settings && !ready) setShowSetup(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [status, settings]);

  const ask = async (text = prompt) => {
    if (!text.trim()) return;
    setAsking(true);
    setError(null);
    setAnswer(null);
    setResults(null);
    try {
      const a = await api.ai.ask(text);
      setAnswer(a);
      setSelected(new Set(a.steps.map((s, i) => (s.executable ? i : -1)).filter((i) => i >= 0)));
    } catch (err) {
      setError(err);
    } finally {
      setAsking(false);
    }
  };

  const execute = async () => {
    if (!answer) return;
    setConfirming(false);
    setRunning(true);
    try {
      const steps = answer.steps.filter((_, i) => selected.has(i)).map((s) => s.step);
      const r = await api.ai.execute(steps);
      setResults(r);
      const failed = r.filter((x) => !x.ok).length;
      toast.push(failed ? "error" : "success", failed ? `${failed} paso(s) fallaron` : "Instalación completada");
    } catch (err) {
      notifyError(toast, err, "No se pudo ejecutar");
    } finally {
      setRunning(false);
    }
  };

  const toggle = (i: number) => setSelected((s) => {
    const n = new Set(s);
    if (n.has(i)) n.delete(i);
    else n.add(i);
    return n;
  });

  return (
    <section className="view">
      <PageHeader title="Asistente IA" subtitle="Pide lo que quieres instalar o configurar: la IA propone los pasos y tú apruebas cada uno">
        <button className="btn" onClick={() => setShowSetup(true)}>
          <KeyRound size={15} /> Proveedor y claves
        </button>
      </PageHeader>

      {ai && (
        <p className="muted small">
          <Bot size={13} /> {PROVIDERS.find((p) => p.id === ai.provider)?.name} · modelo {ai[modelField(ai.provider)] || "sin elegir"}
          {!ready && <span className="warn-text"> · configura el proveedor para empezar</span>}
        </p>
      )}

      <div className="card">
        <textarea
          className="input"
          rows={3}
          value={prompt}
          maxLength={4000}
          placeholder="Ej.: Quiero empezar a programar en Go y necesito también un cliente de bases de datos"
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void ask();
          }}
          style={{ width: "100%", resize: "vertical" }}
        />
        <div className="toolbar">
          <div className="chips">
            {EXAMPLES.map((ex) => (
              <button key={ex} className="chip" onClick={() => setPrompt(ex)}>
                {ex}
              </button>
            ))}
          </div>
          <button className="btn btn-primary" disabled={!ready || asking || !prompt.trim()} onClick={() => void ask()} title="Ctrl+Enter">
            {asking ? <Loader2 size={15} className="spin" /> : <Send size={15} />} Proponer plan
          </button>
        </div>
        <p className="muted small">
          Se envía tu petición y un resumen del equipo (sistema, gestores, Flatpaks y repos instalados). Nunca claves, tokens ni el contenido de tus archivos.
        </p>
      </div>

      <ErrorBanner error={error} />
      {asking && (
        <p className="muted">
          <Loader2 size={14} className="spin" /> Pensando el plan más limpio para tu equipo…
        </p>
      )}

      {answer && (
        <div className="card">
          <h3>Plan propuesto</h3>
          <p>{answer.summary}</p>
          {answer.warnings.map((w) => (
            <p key={w} className="warn-text small">
              <ShieldAlert size={13} /> {w}
            </p>
          ))}
          <ul className="version-list">
            {answer.steps.map((s, i) => (
              <StepRow key={i} step={s} checked={selected.has(i)} onToggle={() => toggle(i)} />
            ))}
          </ul>
          <div className="toolbar">
            <span className="muted small">
              {answer.provider} · {answer.model} · {answer.inputTokens.toLocaleString()} tokens de entrada, {answer.outputTokens.toLocaleString()} de salida
            </span>
            <button className="btn btn-primary" disabled={selected.size === 0 || running} onClick={() => setConfirming(true)}>
              {running ? <Loader2 size={15} className="spin" /> : <Play size={15} />} Ejecutar {selected.size} paso(s)
            </button>
          </div>
        </div>
      )}

      {results && (
        <div className="card">
          <h3>Resultado</h3>
          <ul className="tool-notes">
            {results.map((r, i) => (
              <li key={i} className={r.ok ? "ok-text" : "warn-text"}>
                {r.ok ? <CheckCircle2 size={13} /> : <XCircle size={13} />} {r.message}
              </li>
            ))}
          </ul>
          <p className="muted small">Lo instalado con apt y Flatpak se ha anotado en tus dotfiles (si existen) para que sea reproducible.</p>
        </div>
      )}

      <ConfirmDialog open={confirming} title="¿Ejecutar el plan?" confirmLabel="Ejecutar" onConfirm={() => void execute()} onCancel={() => setConfirming(false)}>
        <p>Se ejecutarán estos pasos (se vuelven a validar antes de cada uno):</p>
        <ul>
          {answer?.steps
            .filter((_, i) => selected.has(i))
            .map((s, i) => (
              <li key={i}>
                <strong>{ACTION_LABEL[s.step.action]}</strong>: {describe(s)}
              </li>
            ))}
        </ul>
        <p className="muted small">apt y Flatpak pedirán tu contraseña de administrador.</p>
      </ConfirmDialog>

      {settings && (
        <SetupModal
          open={showSetup}
          settings={settings}
          configured={configured}
          onClose={() => setShowSetup(false)}
          onSaved={(s) => {
            setSettings(() => s);
            void refreshStatus();
          }}
          onKeysChanged={() => void Promise.all([refreshStatus(), refreshSettings()])}
        />
      )}
    </section>
  );
}

function describe(s: ValidatedStep): string {
  const st = s.step;
  if (st.action === "apt_install") return st.packages.join(", ");
  if (st.action === "flatpak_install") return st.app_id;
  if (st.action === "mise_use") return `${st.tool}@${st.version}`;
  return st.title;
}

function StepRow({ step: s, checked, onToggle }: { step: ValidatedStep; checked: boolean; onToggle: () => void }) {
  const toast = useToast();
  const pill = s.status === "ok" ? "pill-ok" : s.status === "installed" ? "pill-muted" : s.status === "manual" ? "pill-warn" : "pill-bad";
  const label = { ok: "Validado", installed: "Ya instalado", manual: "Manual", invalid: "No válido" }[s.status] ?? s.status;
  return (
    <li>
      <div className="version-main">
        {s.executable && <input type="checkbox" checked={checked} onChange={onToggle} aria-label={`Ejecutar ${s.step.title}`} />}
        <strong>{s.step.title}</strong>
        <span className="tag">{ACTION_LABEL[s.step.action] ?? s.step.action}</span>
        <span className={`pill ${pill}`}>{label}</span>
      </div>
      <div className="muted small">
        {s.step.reason}
        {s.step.action !== "manual" && <span className="mono"> · {describe(s)}</span>}
        <br />
        {s.detail}
      </div>
      {s.step.action === "manual" && s.step.commands.length > 0 && (
        <div className="cmd">
          <pre className="log-box small-box">{s.step.commands.join("\n")}</pre>
          <button
            className="icon-btn"
            title="Copiar comandos" aria-label="Copiar comandos"
            onClick={() => {
              void navigator.clipboard.writeText(s.step.commands.join("\n"));
              toast.push("success", "Comandos copiados: revísalos antes de ejecutarlos");
            }}
          >
            <Copy size={14} />
          </button>
        </div>
      )}
    </li>
  );
}

function SetupModal({ open, settings, configured, onClose, onSaved, onKeysChanged }: { open: boolean; settings: Settings; configured: string[]; onClose: () => void; onSaved: (s: Settings) => void; onKeysChanged: () => void }) {
  const toast = useToast();
  const [draft, setDraft] = useState(settings.ai);
  const [key, setKey] = useState("");
  const [models, setModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const provider = PROVIDERS.find((p) => p.id === draft.provider) ?? PROVIDERS[0]!;
  const hasKey = configured.includes(draft.provider);

  useEffect(() => setDraft(settings.ai), [settings.ai]);
  useEffect(() => setModels([]), [draft.provider]);

  const loadModels = async () => {
    setLoadingModels(true);
    try {
      setModels(await api.ai.models(draft.provider));
    } catch (err) {
      toast.push("error", "No se pudieron cargar los modelos", errorMessage(err));
    } finally {
      setLoadingModels(false);
    }
  };

  const saveKey = async () => {
    try {
      await api.ai.setKey(draft.provider, key);
      setKey("");
      toast.push("success", "Clave guardada en el llavero cifrado");
      onKeysChanged();
    } catch (err) {
      toast.push("error", "No se pudo guardar la clave", errorMessage(err));
    }
  };

  const deleteKey = async () => {
    try {
      await api.ai.deleteKey(draft.provider);
      toast.push("success", "Clave eliminada del llavero");
      onKeysChanged();
    } catch (err) {
      toast.push("error", "No se pudo eliminar", errorMessage(err));
    }
  };

  const save = async () => {
    try {
      const saved = await api.settings.save({ ...settings, ai: draft });
      onSaved(saved);
      toast.push("success", "Asistente configurado");
      onClose();
    } catch (err) {
      toast.push("error", "No se pudo guardar", errorMessage(err));
    }
  };

  const field = modelField(draft.provider);

  return (
    <Modal
      open={open}
      title="Proveedor de IA"
      onClose={onClose}
      footer={
        <button className="btn btn-primary" onClick={() => void save()}>
          Guardar
        </button>
      }
    >
      <div className="form-stack">
        <div className="form-row">
          <span className="form-label">Proveedor</span>
          <div className="provider-grid" role="radiogroup" aria-label="Proveedor">
            {PROVIDERS.map((p) => (
              <button
                key={p.id}
                role="radio"
                aria-checked={draft.provider === p.id}
                className={`choice choice-compact ${draft.provider === p.id ? "is-active" : ""}`}
                onClick={() => setDraft({ ...draft, provider: p.id })}
              >
                <strong>{p.name}</strong>
                <span className="muted small">{!p.needsKey ? "Sin clave" : configured.includes(p.id) ? "✓ Clave guardada" : "Necesita clave"}</span>
              </button>
            ))}
          </div>
        </div>

        {provider.needsKey ? (
          <div className="form-row">
            <span className="form-label">
              API key {hasKey && <span className="pill pill-ok">Guardada en el llavero</span>}
            </span>
            <div className="inline-form">
              <input className="input" type="password" autoComplete="off" value={key} placeholder={hasKey ? "Sustituir la clave guardada" : "Pega aquí tu clave"} onChange={(e) => setKey(e.target.value)} />
              <button className="btn" disabled={!key.trim()} onClick={() => void saveKey()}>
                <KeyRound size={14} /> Guardar
              </button>
              {hasKey && (
                <button className="icon-btn" title="Eliminar la clave" aria-label="Eliminar la clave" onClick={() => void deleteKey()}>
                  <Trash2 size={14} />
                </button>
              )}
            </div>
            <span className="muted small">Consíguela en {provider.keyUrl}. Se guarda cifrada en el llavero del escritorio, nunca en un archivo.</span>
          </div>
        ) : (
          <div className="form-row">
            <span className="form-label">Dirección de Ollama</span>
            <input className="input" value={draft.ollama_url} onChange={(e) => setDraft({ ...draft, ollama_url: e.target.value })} />
            <span className="muted small">Instala Ollama y descarga un modelo (p. ej. «ollama pull qwen2.5:7b»). Todo se queda en tu PC.</span>
          </div>
        )}

        <div className="form-row">
          <span className="form-label">Modelo</span>
          <div className="inline-form">
            <input className="input" value={draft[field]} placeholder="Escribe o elige de la lista" onChange={(e) => setDraft({ ...draft, [field]: e.target.value })} />
            <button className="btn" disabled={(provider.needsKey && !hasKey) || loadingModels} onClick={() => void loadModels()} title={provider.needsKey && !hasKey ? "Guarda primero la clave" : "Consultar los modelos disponibles en tu cuenta"}>
              {loadingModels ? <Loader2 size={14} className="spin" /> : <RefreshCw size={14} />} Ver modelos
            </button>
          </div>
          {(() => {
            const suggestions = models.length ? models : (SUGGESTED[draft.provider] ?? []);
            const q = draft[field].trim().toLowerCase();
            const shown = models.length && q && !models.includes(draft[field]) ? suggestions.filter((m) => m.toLowerCase().includes(q)) : suggestions;
            if (!shown.length) return <span className="muted small">{provider.needsKey && !hasKey ? "Guarda tu clave y pulsa «Ver modelos» para elegir de tu cuenta." : "Pulsa «Ver modelos» para elegir de la lista."}</span>;
            return (
              <>
                <span className="muted small">{models.length ? `${shown.length} modelo(s) de chat disponibles en tu cuenta` : "Sugeridos"}</span>
                <ul className="model-list" role="listbox" aria-label="Modelos">
                  {shown.map((m) => (
                    <li key={m}>
                      <button role="option" aria-selected={draft[field] === m} className={draft[field] === m ? "is-active" : undefined} onClick={() => setDraft({ ...draft, [field]: m })}>
                        <span className="mono">{m}</span>
                        {draft[field] === m && <Check size={14} />}
                      </button>
                    </li>
                  ))}
                </ul>
              </>
            );
          })()}
          {draft.provider === "anthropic" && <span className="muted small">Recomendado: claude-opus-5-5 (con respaldo automático si un filtro rechaza la petición).</span>}
        </div>
      </div>
    </Modal>
  );
}
