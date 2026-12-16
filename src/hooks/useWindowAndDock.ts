import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { logUiError, onUiError } from "../utils/log";
import type { BuddyState, DockEdge, DockStatePayload } from "../types";

export type WindowAnimPhase =
  | "idle"
  | "to-window"
  | "leaving-island"
  | "leaving-pill"
  | "island-in"
  | "max-pulse";

interface UseWindowAndDockParams {
  buddyState: BuddyState;
  stateRef: React.MutableRefObject<BuddyState>;
  dockEdgeRef: React.MutableRefObject<DockEdge>;
  setDockEdge: React.Dispatch<React.SetStateAction<DockEdge>>;
  snapPreviewRef: React.MutableRefObject<DockEdge | null>;
  setSnapPreview: React.Dispatch<React.SetStateAction<DockEdge | null>>;
  isDraggingRef: React.MutableRefObject<boolean>;
  pillRectRef: React.RefObject<SVGRectElement | null>;
  applyVisualTargets: (next: BuddyState, thinkingOverride?: boolean) => void;
  transitionTo: (next: BuddyState) => void;
  restStateOrMusic: () => BuddyState;
}

/**
 * Manages full desktop window mode transitions, maximize toggle, magnetic dock reset,
 * and native pointer-drag edge snapping for the Dynamic Island capsule.
 */
export function useWindowAndDock({
  buddyState,
  stateRef,
  dockEdgeRef,
  setDockEdge,
  snapPreviewRef,
  setSnapPreview,
  isDraggingRef,
  pillRectRef,
  applyVisualTargets,
  transitionTo,
  restStateOrMusic,
}: UseWindowAndDockParams) {
  const [isWindowMode, setIsWindowMode] = useState(false);
  const [isWindowMaximized, setIsWindowMaximized] = useState(false);
  const [windowAnimPhase, setWindowAnimPhase] = useState<WindowAnimPhase>("idle");

  const windowAnimTimerRef = useRef<number | null>(null);
  const dragStepInFlightRef = useRef(false);
  const dragMetaRef = useRef<{
    active: boolean;
    pointerId: number;
    startX: number;
    startY: number;
    moved: boolean;
  } | null>(null);

  useEffect(() => {
    if (buddyState !== "expanded" && isWindowMode) {
      setIsWindowMode(false);
      setIsWindowMaximized(false);
    }
  }, [buddyState, isWindowMode]);

  const handleEnterWindowMode = () => {
    if (isWindowMode || windowAnimPhase !== "idle") return;
    if (windowAnimTimerRef.current) window.clearTimeout(windowAnimTimerRef.current);
    setWindowAnimPhase("to-window");
    windowAnimTimerRef.current = window.setTimeout(() => {
      void invoke<boolean>("set_window_mode", { enabled: true, maximized: false })
        .then((max) => {
          setIsWindowMaximized(Boolean(max));
          setIsWindowMode(true);
          setWindowAnimPhase("idle");
        })
        .catch((err) => {
          logUiError("set_window_mode", err);
          setIsWindowMode(true);
          setWindowAnimPhase("idle");
        });
    }, 120);
  };

  const handleExitWindowMode = (collapseToPill = false) => {
    if (!isWindowMode) {
      if (collapseToPill) transitionTo(restStateOrMusic());
      return;
    }
    if (windowAnimTimerRef.current) window.clearTimeout(windowAnimTimerRef.current);
    setWindowAnimPhase(collapseToPill ? "leaving-pill" : "leaving-island");
    windowAnimTimerRef.current = window.setTimeout(() => {
      setIsWindowMode(false);
      setIsWindowMaximized(false);
      if (collapseToPill) {
        setWindowAnimPhase("idle");
        void invoke("set_window_mode", { enabled: false })
          .then(() => {
            applyVisualTargets("expanded");
            requestAnimationFrame(() => transitionTo(restStateOrMusic()));
          })
          .catch((err) => {
            logUiError("set_window_mode", err);
            transitionTo(restStateOrMusic());
          });
      } else {
        setWindowAnimPhase("island-in");
        void invoke("set_window_mode", { enabled: false })
          .then(() => {
            applyVisualTargets("expanded");
            windowAnimTimerRef.current = window.setTimeout(() => setWindowAnimPhase("idle"), 220);
          })
          .catch((err) => {
            logUiError("set_window_mode", err);
            setWindowAnimPhase("idle");
          });
      }
    }, 165);
  };

  const handleToggleWindowMaximize = () => {
    if (!isWindowMode) return;
    setWindowAnimPhase("max-pulse");
    void invoke<boolean>("toggle_window_maximize")
      .then((max) => {
        setIsWindowMaximized(Boolean(max));
        window.setTimeout(() => {
          setWindowAnimPhase((cur) => (cur === "max-pulse" ? "idle" : cur));
        }, 210);
      })
      .catch((err) => {
        logUiError("toggle_window_maximize", err);
        setWindowAnimPhase("idle");
      });
  };

  const handleResetDock = () => {
    void invoke<DockStatePayload>("reset_dock_position")
      .then((res) => {
        const edge = (res.dock_edge || "top") as DockEdge;
        dockEdgeRef.current = edge;
        setDockEdge(edge);
        snapPreviewRef.current = null;
        setSnapPreview(null);
        applyVisualTargets(stateRef.current);
      })
      .catch(onUiError("reset_dock_position"));
  };

  const handleDragPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, textarea, select, a")) return;
    if (stateRef.current !== "expanded" && pillRectRef.current) {
      const pr = pillRectRef.current.getBoundingClientRect();
      if (
        e.clientX < pr.left ||
        e.clientX > pr.right ||
        e.clientY < pr.top ||
        e.clientY > pr.bottom
      ) {
        return;
      }
    }
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch (err) {
      logUiError("setPointerCapture", err);
    }
    dragMetaRef.current = {
      active: true,
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      moved: false,
    };
  };

  const handleDragPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const meta = dragMetaRef.current;
    if (!meta || !meta.active || meta.pointerId !== e.pointerId) return;

    if (!meta.moved) {
      const dist = Math.hypot(e.clientX - meta.startX, e.clientY - meta.startY);
      if (dist <= 5) return;
      meta.moved = true;
      isDraggingRef.current = true;
      void invoke("begin_buddy_drag").catch(onUiError("begin_buddy_drag"));
      return;
    }

    if (dragStepInFlightRef.current) return;
    dragStepInFlightRef.current = true;
    void invoke<DockStatePayload>("step_buddy_drag")
      .then((res) => {
        const edge = (res.dock_edge || "free") as DockEdge;
        if (edge !== dockEdgeRef.current) {
          dockEdgeRef.current = edge;
          setDockEdge(edge);
          applyVisualTargets(stateRef.current);
        }
        const nextSnap = (res.snap_preview ?? null) as DockEdge | null;
        if (nextSnap !== snapPreviewRef.current) {
          snapPreviewRef.current = nextSnap;
          setSnapPreview(nextSnap);
        }
      })
      .catch(onUiError("step_buddy_drag"))
      .finally(() => {
        dragStepInFlightRef.current = false;
      });
  };

  const handleDragPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const meta = dragMetaRef.current;
    if (!meta || !meta.active || meta.pointerId !== e.pointerId) return;
    dragMetaRef.current = null;
    try {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
    } catch (err) {
      logUiError("releasePointerCapture", err);
    }

    if (meta.moved) {
      isDraggingRef.current = false;
      void invoke<DockStatePayload>("end_buddy_drag")
        .then((res) => {
          const edge = (res.dock_edge || "top") as DockEdge;
          dockEdgeRef.current = edge;
          setDockEdge(edge);
          snapPreviewRef.current = null;
          setSnapPreview(null);
          applyVisualTargets(stateRef.current);
        })
        .catch(onUiError("end_buddy_drag"));
    } else if (stateRef.current !== "expanded") {
      transitionTo("expanded");
    }
  };

  return {
    isWindowMode,
    isWindowMaximized,
    windowAnimPhase,
    handleEnterWindowMode,
    handleExitWindowMode,
    handleToggleWindowMaximize,
    handleResetDock,
    handleDragPointerDown,
    handleDragPointerMove,
    handleDragPointerUp,
  };
}
