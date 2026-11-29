import { useLayoutEffect, useRef, useState } from "react";

/**
 * Pinta solo las filas de una tabla larga que están a la vista (más un margen):
 * el resto se sustituye por espacio vacío del mismo alto, así que el
 * desplazamiento y la barra no cambian. Menos trabajo para WebKit en tablas que
 * se refrescan a menudo (Procesos, Servicios, Aplicaciones).
 */
export function useWindowedRows(count: number, active: boolean, estimate = 36, overscan = 15) {
  const ref = useRef<HTMLTableSectionElement>(null);
  const rowHeight = useRef(estimate);
  const [range, setRange] = useState<[number, number]>([0, Math.min(count, 60)]);

  useLayoutEffect(() => {
    const body = ref.current;
    const scroller = body?.closest(".content") as HTMLElement | null;
    if (!body || !scroller || !active) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      const sample = body.querySelector<HTMLElement>("tr[data-row]");
      const h = sample?.getBoundingClientRect().height;
      if (h) rowHeight.current = h;
      const top = body.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      const start = Math.max(0, Math.floor(-top / rowHeight.current) - overscan);
      const end = Math.min(count, Math.max(start, Math.ceil((scroller.clientHeight - top) / rowHeight.current) + overscan));
      setRange((r) => (r[0] === start && r[1] === end ? r : [start, end]));
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    update();
    scroller.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", schedule);
    return () => {
      scroller.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", schedule);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [count, active, overscan]);

  const [start, end] = [Math.min(range[0], count), Math.min(range[1], count)];
  return {
    ref,
    start,
    end,
    padTop: start * rowHeight.current,
    padBottom: Math.max(0, (count - end) * rowHeight.current),
  };
}
