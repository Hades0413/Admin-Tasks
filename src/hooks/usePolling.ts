import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";

/**
 * ¿La ventana está a la vista? WebKitGTK no marca `document.hidden` al
 * minimizar, así que el backend avisa con un evento al minimizar u ocultar.
 */
let appVisible = true;
const visibilityListeners = new Set<() => void>();
void listen<boolean>("app://visibility", (e) => {
  appVisible = e.payload;
  if (appVisible) visibilityListeners.forEach((fn) => fn());
}).catch(() => undefined);

/** Avisa cada vez que la ventana vuelve a la vista; devuelve cómo darse de baja. */
export function onAppVisible(listener: () => void): () => void {
  visibilityListeners.add(listener);
  return () => {
    visibilityListeners.delete(listener);
  };
}

export function isAppVisible(): boolean {
  return appVisible && !document.hidden;
}

interface PollingState<T> {
  data: T | undefined;
  error: unknown;
  loading: boolean;
  refresh: () => Promise<void>;
  /** Sustituye localmente los datos (p. ej. tras una acción optimista). */
  mutate: (updater: (prev: T | undefined) => T | undefined) => void;
}

/**
 * Ejecuta `fetcher` periódicamente mientras `enabled` sea true y la ventana
 * esté visible. Nunca solapa dos peticiones y conserva los últimos datos
 * válidos si una petición falla.
 */
export function usePolling<T>(fetcher: () => Promise<T>, intervalMs: number | null, enabled = true): PollingState<T> {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(true);
  const inFlight = useRef(false);
  const fetcherRef = useRef(fetcher);
  fetcherRef.current = fetcher;

  const refresh = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const result = await fetcherRef.current();
      setData(result);
      setError(null);
    } catch (err) {
      setError(err);
    } finally {
      inFlight.current = false;
      setLoading(false);
    }
  }, []);

  const fetchedOnce = useRef(false);

  useEffect(() => {
    // Aunque la pestaña esté oculta se hace una carga inicial (precarga), pero
    // el refresco periódico solo corre mientras está visible.
    if (!enabled) {
      if (!fetchedOnce.current) {
        fetchedOnce.current = true;
        void refresh();
      }
      return;
    }
    fetchedOnce.current = true;
    void refresh();
    if (intervalMs === null) return;
    const id = window.setInterval(() => {
      if (isAppVisible()) void refresh();
    }, intervalMs);
    // Al volver a mostrar la ventana, datos frescos sin esperar al siguiente intervalo.
    const onVisible = () => void refresh();
    const unsubscribe = onAppVisible(onVisible);
    return () => {
      window.clearInterval(id);
      unsubscribe();
    };
  }, [enabled, intervalMs, refresh]);

  const mutate = useCallback((updater: (prev: T | undefined) => T | undefined) => setData(updater), []);

  return { data, error, loading, refresh, mutate };
}
