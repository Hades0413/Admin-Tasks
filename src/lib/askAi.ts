/**
 * Abrir el Asistente IA con una pregunta ya escrita (p. ej. «Explícame este
 * aviso»). La pestaña puede no estar cargada aún, así que la pregunta queda
 * pendiente hasta que la recoja.
 */
let pending: string | null = null;

export const ASK_AI_EVENT = "admin-tasks:ask-ai";

export function askAi(text: string): void {
  pending = text;
  window.dispatchEvent(new CustomEvent(ASK_AI_EVENT, { detail: text }));
}

/** La pestaña del asistente recoge la pregunta pendiente (una sola vez). */
export function takePendingQuestion(): string | null {
  const q = pending;
  pending = null;
  return q;
}
