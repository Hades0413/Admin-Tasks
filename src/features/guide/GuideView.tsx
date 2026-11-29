import { BookOpen, ShieldCheck } from "lucide-react";
import { useMemo, useState } from "react";

import { PageHeader, SearchInput } from "../../components/Common";
import { SECTIONS, TOPICS } from "../../lib/guideTopics";

const normalize = (s: string) => s.toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "");

/** Guía: qué hace cada parte de la app y cómo se usa. */
export function GuideView() {
  const [query, setQuery] = useState("");
  const results = useMemo(() => {
    const words = normalize(query.trim()).split(/\s+/).filter(Boolean);
    if (!words.length) return TOPICS;
    return TOPICS.filter((t) => {
      const hay = normalize(`${t.title} ${t.what} ${t.how.join(" ")} ${t.note ?? ""}`);
      return words.every((w) => hay.includes(w));
    });
  }, [query]);

  return (
    <section className="view guide">
      <PageHeader title="Guía" subtitle="Qué hace cada parte de Admin Tasks y cómo usarla">
        <SearchInput value={query} onChange={setQuery} placeholder="Buscar en la guía… (p. ej. «disco», «contraseña»)" />
      </PageHeader>

      <div className="card guide-safety">
        <h3>
          <ShieldCheck size={16} /> Cómo te protege la app
        </h3>
        <ul>
          <li>Nunca se ejecuta como administrador: pide permiso solo para tareas concretas de una lista cerrada, con los datos validados.</li>
          <li>No ejecuta comandos libres, tampoco los que proponga la IA.</li>
          <li>Las claves (API keys) van al llavero cifrado del escritorio, nunca a archivos.</li>
          <li>Antes de tocar archivos del sistema (como /etc/fstab) hace una copia y la restaura si algo falla.</li>
          <li>Cada cambio queda en el Historial y, cuando es seguro, se puede deshacer.</li>
        </ul>
      </div>

      {SECTIONS.map((section) => {
        const list = results.filter((t) => t.section === section);
        if (!list.length) return null;
        return (
          <div key={section} className="guide-section">
            <h4 className="muted small">{section}</h4>
            {list.map((t) => (
              <details key={t.id} className="card guide-topic" open={query.trim().length > 0}>
                <summary>
                  <BookOpen size={15} /> {t.title}
                </summary>
                <p>{t.what}</p>
                <ol>
                  {t.how.map((h) => (
                    <li key={h}>{h}</li>
                  ))}
                </ol>
                {t.note && <p className="muted small guide-note">{t.note}</p>}
              </details>
            ))}
          </div>
        );
      })}
      {results.length === 0 && <p className="muted">Nada en la guía coincide con «{query}».</p>}
    </section>
  );
}
