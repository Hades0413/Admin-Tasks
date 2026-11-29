import { ApiError, errorMessage } from "../api";
import type { ToastApi } from "../components/Toast";

/** ¿El usuario canceló la ventana de contraseña (polkit)? */
export const isAuthRejected = (err: unknown) => err instanceof ApiError && err.kind === "authRejected";

/**
 * Muestra el error de una acción: «Cancelado» (informativo) si el usuario
 * cerró la ventana de contraseña; si no, el título y el detalle del error.
 */
export function notifyError(toast: ToastApi, err: unknown, title: string): void {
  if (isAuthRejected(err)) toast.push("info", "Cancelado");
  else toast.push("error", title, errorMessage(err));
}
