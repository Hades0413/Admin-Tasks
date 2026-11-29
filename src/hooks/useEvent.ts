import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef } from "react";

/** Suscripción a un evento del backend con limpieza segura al desmontar. */
export function useEvent<T>(name: string, handler: (payload: T) => void, enabled = true) {
  const ref = useRef(handler);
  ref.current = handler;

  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<T>(name, ({ payload }) => ref.current(payload)).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [name, enabled]);
}
