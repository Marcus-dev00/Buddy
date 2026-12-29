export type UiToastLevel = "info" | "warn" | "error";

export interface UiToastEvent {
  id: number;
  level: UiToastLevel;
  message: string;
}

type ToastListener = (toast: UiToastEvent) => void;
const listeners = new Set<ToastListener>();
let nextToastId = 1;

export function subscribeUiToasts(listener: ToastListener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function notifyUiToast(message: string, level: UiToastLevel = "info"): void {
  const trimmed = message.trim();
  if (!trimmed) return;
  const ev: UiToastEvent = { id: nextToastId++, level, message: trimmed };
  for (const fn of listeners) {
    fn(ev);
  }
}

/**
 * Lightweight frontend diagnostic reporter so UI/IPC failures are never
 * silently swallowed, and optionally surfaced via lightweight UI toasts.
 */
export function logUiError(context: string, err: unknown, surfaceToUser = false): void {
  console.warn(`[Buddy:${context}]`, err);
  if (surfaceToUser) {
    const detail = err instanceof Error ? err.message : String(err);
    notifyUiToast(`${context}: ${detail}`.slice(0, 120), "error");
  }
}

export function onUiError(context: string, surfaceToUser = false): (err: unknown) => void {
  return (err: unknown) => {
    logUiError(context, err, surfaceToUser);
  };
}
