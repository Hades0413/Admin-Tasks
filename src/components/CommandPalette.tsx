import { CornerDownLeft, Search } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ComponentType } from "react";

export interface PaletteItem {
  id: string;
  label: string;
  section: string;
  icon: ComponentType<{ size?: number }>;
  /** Palabras con las que también se encuentra (sinónimos, tareas). */
  keywords?: string;
}

const normalize = (s: string) => s.toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "");

/** Paleta de comandos (Ctrl+K): escribir para saltar a cualquier pestaña o tarea. */
export function CommandPalette({ open, items, onSelect, onClose }: { open: boolean; items: PaletteItem[]; onSelect: (id: string) => void; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (open && !d.open) {
      setQuery("");
      setIndex(0);
      d.showModal();
      window.setTimeout(() => input.current?.focus(), 0);
    } else if (!open && d.open) {
      d.close();
    }
  }, [open]);

  const results = useMemo(() => {
    const q = normalize(query.trim());
    if (!q) return items;
    const words = q.split(/\s+/);
    return items.filter((it) => {
      const hay = normalize(`${it.label} ${it.section} ${it.keywords ?? ""}`);
      return words.every((w) => hay.includes(w));
    });
  }, [items, query]);

  const choose = (it: PaletteItem | undefined) => {
    if (!it) return;
    onSelect(it.id);
    onClose();
  };

  return (
    <dialog ref={dialog} className="dialog palette" onClose={onClose} onClick={(e) => e.target === dialog.current && onClose()}>
      <div className="palette-search">
        <Search size={16} aria-hidden />
        <input
          ref={input}
          value={query}
          placeholder="Buscar pestaña o tarea… (p. ej. «montar disco», «modo juego», «actualizar»)"
          aria-label="Buscar"
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setIndex((i) => Math.min(i + 1, results.length - 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setIndex((i) => Math.max(i - 1, 0));
            } else if (e.key === "Enter") {
              e.preventDefault();
              choose(results[index]);
            }
          }}
        />
        <kbd>Esc</kbd>
      </div>
      <ul className="palette-list" role="listbox">
        {results.map((it, i) => {
          const Icon = it.icon;
          return (
            <li key={it.id} role="option" aria-selected={i === index}>
              <button className={i === index ? "is-active" : undefined} onMouseEnter={() => setIndex(i)} onClick={() => choose(it)}>
                <Icon size={16} />
                <span>{it.label}</span>
                <span className="muted small">{it.section}</span>
                {i === index && <CornerDownLeft size={13} className="muted" />}
              </button>
            </li>
          );
        })}
        {results.length === 0 && <li className="muted small palette-empty">Sin resultados</li>}
      </ul>
    </dialog>
  );
}
