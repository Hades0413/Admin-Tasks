import { useCallback, useEffect, useRef, useState } from "react";

import { api, type JobStatus } from "../api";

type Kind = "backup" | "rescue" | "restore";

/**
 * Estado de una tarea larga. Solo consulta (cada segundo) mientras la tarea
 * está en marcha y la pestaña está activa: en reposo no gasta nada.
 */
export function useJob(kind: Kind, active: boolean) {
  const [job, setJob] = useState<JobStatus | null>(null);
  const timer = useRef<number | null>(null);
  const chain = useRef(0);
  const mounted = useRef(true);

  const poll = useCallback(async () => {
    try {
      const s = await api.jobs.status(kind);
      setJob(s);
      return s;
    } catch {
      return null;
    }
  }, [kind]);

  /** Invalida la cadena en curso: ni su temporizador ni su respuesta pendiente siguen. */
  const stop = useCallback(() => {
    chain.current += 1;
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
  }, []);

  /** Llamar tras lanzar la tarea para empezar a seguirla. */
  const follow = useCallback(() => {
    stop();
    if (!mounted.current) return;
    const id = chain.current;
    const tick = async () => {
      const s = await poll();
      if (id === chain.current && s?.running) timer.current = window.setTimeout(() => void tick(), 1000);
    };
    void tick();
  }, [poll, stop]);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      stop();
    };
  }, [stop]);

  useEffect(() => {
    if (!active) return;
    follow();
    return stop;
  }, [active, follow, stop]);

  return { job, follow, refresh: poll };
}
