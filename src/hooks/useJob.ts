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

  const poll = useCallback(async () => {
    try {
      const s = await api.jobs.status(kind);
      setJob(s);
      return s;
    } catch {
      return null;
    }
  }, [kind]);

  useEffect(() => {
    if (!active) return;
    let stop = false;
    const tick = async () => {
      const s = await poll();
      if (!stop && s?.running) timer.current = window.setTimeout(() => void tick(), 1000);
    };
    void tick();
    return () => {
      stop = true;
      if (timer.current) window.clearTimeout(timer.current);
    };
  }, [active, poll]);

  /** Llamar tras lanzar la tarea para empezar a seguirla. */
  const follow = useCallback(() => {
    const tick = async () => {
      const s = await poll();
      if (s?.running) timer.current = window.setTimeout(() => void tick(), 1000);
    };
    void tick();
  }, [poll]);

  return { job, follow, refresh: poll };
}
