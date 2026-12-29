import { useEffect, useState } from "react";
import { AlertTriangle, Info, X } from "lucide-react";
import { subscribeUiToasts, type UiToastEvent } from "../utils/log";

/**
 * Sleek auto-dismissing toast overlay for surfacing key background statuses
 * (hotkey conflicts, IPC/Agent errors, memory saves) without blocking workflow.
 */
export function ToastBar() {
  const [toast, setToast] = useState<UiToastEvent | null>(null);

  useEffect(() => {
    let timer: number | null = null;
    const unsub = subscribeUiToasts((ev) => {
      setToast(ev);
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        setToast((cur) => (cur?.id === ev.id ? null : cur));
      }, ev.level === "error" ? 4500 : 3000);
    });
    return () => {
      if (timer !== null) window.clearTimeout(timer);
      unsub();
    };
  }, []);

  if (!toast) return null;

  const tone =
    toast.level === "error"
      ? "bg-rose-950/90 border-rose-400/35 text-rose-100"
      : toast.level === "warn"
      ? "bg-amber-950/90 border-amber-400/35 text-amber-100"
      : "bg-zinc-900/95 border-sky-400/30 text-sky-50";

  return (
    <div className="pointer-events-auto mb-1.5 shrink-0 flex justify-center">
      <div
        className={`w-full rounded-xl border px-2.5 py-1.5 text-[10.5px] shadow-lg backdrop-blur-md flex items-center justify-between gap-2 ${tone}`}
      >
        <div className="min-w-0 flex items-center gap-1.5">
          {toast.level === "info" ? (
            <Info className="w-3.5 h-3.5 text-sky-300 shrink-0" />
          ) : (
            <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
          )}
          <span className="truncate">{toast.message}</span>
        </div>
        <button
          type="button"
          onClick={() => setToast(null)}
          className="text-white/50 hover:text-white transition shrink-0"
        >
          <X className="w-3 h-3" />
        </button>
      </div>
    </div>
  );
}
