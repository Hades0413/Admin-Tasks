import { useMemo, useState } from "react";

export type SortDir = "asc" | "desc";

export interface SortState<K extends string> {
  key: K;
  dir: SortDir;
}

/** Ordenación de tablas por columna con alternancia asc/desc. */
export function useSort<T, K extends string>(
  rows: readonly T[],
  initial: SortState<K>,
  accessors: Record<K, (row: T) => string | number>,
) {
  const [sort, setSort] = useState<SortState<K>>(initial);

  const sorted = useMemo(() => {
    const get = accessors[sort.key];
    const factor = sort.dir === "asc" ? 1 : -1;
    return [...rows].sort((a, b) => {
      const va = get(a);
      const vb = get(b);
      if (typeof va === "number" && typeof vb === "number") return (va - vb) * factor;
      return String(va).localeCompare(String(vb), "es", { numeric: true }) * factor;
    });
    // `accessors` es estable por definición (objeto literal de módulo o memo).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rows, sort]);

  const toggle = (key: K) =>
    setSort((prev) => {
      if (prev.key === key) return { key, dir: prev.dir === "asc" ? "desc" : "asc" };
      // Las columnas numéricas empiezan de mayor a menor (como el Administrador de Windows).
      const first = rows[0];
      const numeric = first !== undefined && typeof accessors[key](first) === "number";
      return { key, dir: numeric ? "desc" : "asc" };
    });

  return { sorted, sort, toggle };
}
