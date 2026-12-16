/**
 * Lightweight frontend diagnostic reporter so UI/IPC failures are never
 * silently swallowed with empty `.catch(() => {})` blocks.
 */
export function logUiError(context: string, err: unknown): void {
  console.warn(`[Buddy:${context}]`, err);
}

export function onUiError(context: string): (err: unknown) => void {
  return (err: unknown) => {
    console.warn(`[Buddy:${context}]`, err);
  };
}
