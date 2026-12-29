import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  ActiveWindowMorph,
  WindowMorphPayload,
  WindowMorphTarget,
} from "../components/WindowMorphOverlay";
import { logUiError, onUiError } from "../utils/log";
import type { BuddyState, DockEdge, DockStatePayload } from "../types";

export type WindowAnimPhase = "idle" | "morphing" | "window-reveal" | "island-in";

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
  snapSpringsToTargets: () => void;
  transitionTo: (next: BuddyState) => void;
  restStateOrMusic: () => BuddyState;
}

/**
 * Manages full desktop window mode transitions with continuous spatial morphing
 * across Island <-> Window <-> Maximized <-> Collapsed Pill, plus magnetic dock reset
 * and native pointer-drag edge snapping.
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
  snapSpringsToTargets,
  transitionTo,
  restStateOrMusic,
}: UseWindowAndDockParams) {
  const [isWindowMode, setIsWindowMode] = useState(false);
  const [isWindowMaximized, setIsWindowMaximized] = useState(false);
  const [windowAnimPhase, setWindowAnimPhase] = useState<WindowAnimPhase>("idle");
  const [activeMorph, setActiveMorph] = useState<ActiveWindowMorph | null>(null);

  const morphBusyRef = useRef(false);
  const phaseTimerRef = useRef<number | null>(null);
  const dragStepInFlightRef = useRef(false);
  const dragMetaRef = useRef<{
    active: boolean;
    pointerId: number;
    startX: number;
    startY: number;
    moved: boolean;
  } | null>(null);

  useEffect(() => {
    if (buddyState !== "expanded" && isWindowMode && !morphBusyRef.current) {
      setIsWindowMode(false);
      setIsWindowMaximized(false);
    }
  }, [buddyState, isWindowMode]);

  useEffect(() => {
    return () => {
      if (phaseTimerRef.current !== null) {
        window.clearTimeout(phaseTimerRef.current);
      }
    };
  }, []);

  const scheduleIdlePhase = useCallback((ms: number) => {
    if (phaseTimerRef.current !== null) {
      window.clearTimeout(phaseTimerRef.current);
    }
    phaseTimerRef.current = window.setTimeout(() => {
      setWindowAnimPhase("idle");
      phaseTimerRef.current = null;
    }, ms);
  }, []);

  const startMorphTo = useCallback(
    (target: WindowMorphTarget) => {
      if (morphBusyRef.current) return;
      morphBusyRef.current = true;
      setWindowAnimPhase("morphing");

      void invoke<WindowMorphPayload>("begin_window_morph", { target })
        .then((payload) => {
          setActiveMorph({ ...payload, target });
        })
        .catch((err) => {
          logUiError("begin_window_morph", err);
          morphBusyRef.current = false;
          setActiveMorph(null);
          setWindowAnimPhase("idle");
        });
    },
    []
  );

  const handleMorphComplete = useCallback(() => {
    const morph = activeMorph;
    if (!morph) {
      morphBusyRef.current = false;
      setWindowAnimPhase("idle");
      return;
    }
    const target = morph.target;
    void invoke<boolean>("finish_window_morph", { target })
      .then((max) => {
        if (target === "window" || target === "maximized") {
          setIsWindowMaximized(Boolean(max));
          setIsWindowMode(true);
          setActiveMorph(null);
          morphBusyRef.current = false;
          setWindowAnimPhase("window-reveal");
          scheduleIdlePhase(220);
        } else if (target === "island") {
          setIsWindowMode(false);
          setIsWindowMaximized(false);
          applyVisualTargets("expanded");
          snapSpringsToTargets();
          setActiveMorph(null);
          morphBusyRef.current = false;
          setWindowAnimPhase("island-in");
          scheduleIdlePhase(200);
        } else {
          // "pill"
          setIsWindowMode(false);
          setIsWindowMaximized(false);
          const rest = restStateOrMusic();
          transitionTo(rest);
          snapSpringsToTargets();
          setActiveMorph(null);
          morphBusyRef.current = false;
          setWindowAnimPhase("idle");
        }
      })
      .catch((err) => {
        logUiError("finish_window_morph", err);
        setActiveMorph(null);
        morphBusyRef.current = false;
        setWindowAnimPhase("idle");
      });
  }, [
    activeMorph,
    applyVisualTargets,
    restStateOrMusic,
    scheduleIdlePhase,
    snapSpringsToTargets,
    transitionTo,
  ]);

  const handleEnterWindowMode = () => {
    if (isWindowMode || morphBusyRef.current) return;
    startMorphTo("window");
  };

  const handleExitWindowMode = (collapseToPill = false) => {
    if (!isWindowMode) {
      if (collapseToPill) transitionTo(restStateOrMusic());
      return;
    }
    startMorphTo(collapseToPill ? "pill" : "island");
  };

  const handleToggleWindowMaximize = () => {
    if (!isWindowMode || morphBusyRef.current) return;
    startMorphTo(isWindowMaximized ? "window" : "maximized");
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
    activeMorph,
    handleMorphComplete,
    handleEnterWindowMode,
    handleExitWindowMode,
    handleToggleWindowMaximize,
    handleResetDock,
    handleDragPointerDown,
    handleDragPointerMove,
    handleDragPointerUp,
  };
}
