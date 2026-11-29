import { invoke } from "@tauri-apps/api/core";

export type ApiErrorKind =
  | "invalidInput"
  | "notFound"
  | "permissionDenied"
  | "authRejected"
  | "systemd"
  | "docker"
  | "io"
  | "config"
  | "timeout"
  | "internal"
  | "unknown";

/** Error normalizado de cualquier comando del backend. */
export class ApiError extends Error {
  constructor(
    readonly kind: ApiErrorKind,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

function toApiError(raw: unknown): ApiError {
  if (raw && typeof raw === "object" && "kind" in raw && "message" in raw) {
    const { kind, message } = raw as { kind: ApiErrorKind; message: string };
    return new ApiError(kind, message);
  }
  return new ApiError("unknown", typeof raw === "string" ? raw : String(raw));
}

export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    throw toApiError(err);
  }
}

export function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}
