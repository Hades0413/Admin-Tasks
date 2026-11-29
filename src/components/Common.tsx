import { AlertTriangle, BookOpen, HelpCircle, Loader2, Search } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";

import type { Topic } from "../lib/guideTopics";
import { navigateTo, useViewId } from "../lib/viewContext";

import { errorMessage } from "../api";

export function PageHeader({ title, subtitle, children }: { title: string; subtitle?: ReactNode; children?: ReactNode }) {
  const viewId = useViewId();
  const [helpOpen, setHelpOpen] = useState(false);
  const hasHelp = viewId !== null && viewId !== "guide";
  return (
    <>
      <header className="page-header">
        <div>
          <h1>{title}</h1>
          {subtitle && <p className="muted">{subtitle}</p>}
          {hasHelp && (
            <button className="help-toggle" aria-expanded={helpOpen} onClick={() => setHelpOpen((v) => !v)}>
              <HelpCircle size={14} aria-hidden /> {helpOpen ? "Ocultar ayuda" : "¿Cómo funciona?"}
            </button>
          )}
        </div>
        {children && <div className="page-actions">{children}</div>}
      </header>
      {hasHelp && helpOpen && <PageHelp viewId={viewId} />}
    </>
  );
}

/** Explicación de la vista actual (de la Guía); los textos se cargan al abrirla. */
function PageHelp({ viewId }: { viewId: string }) {
  const [topic, setTopic] = useState<Topic | null | undefined>(undefined);
  useEffect(() => {
    let alive = true;
    void import("../lib/guideTopics").then((m) => alive && setTopic(m.TOPICS.find((t) => t.id === viewId) ?? null));
    return () => {
      alive = false;
    };
  }, [viewId]);
  if (topic === undefined) return null;
  return (
    <section className="page-help" aria-label="Ayuda de esta pestaña">
      {topic ? (
        <>
          <p>{topic.what}</p>
          <ol>
            {topic.how.map((h) => (
              <li key={h}>{h}</li>
            ))}
          </ol>
          {topic.note && <p className="page-help-note">{topic.note}</p>}
        </>
      ) : (
        <p className="muted">Esta pestaña aún no tiene ayuda propia.</p>
      )}
      <div className="page-help-foot">
        <button className="btn btn-small" onClick={() => navigateTo("guide")}>
          <BookOpen size={13} aria-hidden /> Abrir la guía completa
        </button>
      </div>
    </section>
  );
}

export function SearchInput({ value, onChange, placeholder }: { value: string; onChange: (v: string) => void; placeholder: string }) {
  return (
    <label className="search">
      <Search size={15} aria-hidden />
      <input
        type="search"
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        spellCheck={false}
        aria-label={placeholder}
      />
    </label>
  );
}

export function ErrorBanner({ error, action }: { error: unknown; action?: ReactNode }) {
  if (!error) return null;
  return (
    <div className="banner banner-error" role="alert">
      <AlertTriangle size={18} aria-hidden />
      <span>{errorMessage(error)}</span>
      {action}
    </div>
  );
}

export function Loading({ label = "Cargando…" }: { label?: string }) {
  return (
    <div className="loading">
      <Loader2 className="spin" size={20} aria-hidden />
      <span>{label}</span>
    </div>
  );
}

export function EmptyState({ icon, title, children }: { icon: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <div className="empty-icon">{icon}</div>
      <h3>{title}</h3>
      {children && <div className="muted">{children}</div>}
    </div>
  );
}

export function Meter({ value, tone }: { value: number; tone?: "ok" | "warn" | "bad" }) {
  const pct = Math.max(0, Math.min(100, value));
  const t = tone ?? (pct > 90 ? "bad" : pct > 75 ? "warn" : "ok");
  return (
    <div className={`meter meter-${t}`} role="meter" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
      <div style={{ width: `${pct}%` }} />
    </div>
  );
}
