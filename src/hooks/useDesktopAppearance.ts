import { useEffect, useState } from "react";

import { api, APPEARANCE_EVENT } from "../api";
import { useEvent } from "./useEvent";
import { onAppVisible, usePolling } from "./usePolling";

/** Sondeo de respaldo cuando no hay portal de ajustes (solo con la ventana visible). */
const FALLBACK_POLL_MS = 60_000;

/** Apariencia del escritorio, actualizada cuando cambia; `enabled` si el tema la sigue. */
export function useDesktopAppearance(enabled: boolean) {
  const [watched, setWatched] = useState(true);
  const { data, refresh } = usePolling(
    async () => {
      const appearance = await api.appearance.get();
      setWatched(appearance.watched);
      return appearance;
    },
    enabled && !watched ? FALLBACK_POLL_MS : null,
    enabled,
  );
  useEvent(APPEARANCE_EVENT, () => void refresh(), enabled);
  // Editar el gtk.css del tema no emite señal: se relee al volver a la ventana.
  useEffect(() => (enabled ? onAppVisible(() => void refresh()) : undefined), [enabled, refresh]);
  return data;
}
