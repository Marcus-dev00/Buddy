import { useLayoutEffect, useEffect, useRef } from "react";
import type React from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  stepBlink,
  stepCaptureFrame,
  stepExpandedFrame,
  stepIdleFrame,
  stepWakeProgress,
} from "../motion/behaviors";
import {
  applyEyePoseAttributes,
  applyFrameTransforms,
  applyPillLayoutGeometry,
  stepMusicOverlayFrame,
  syncMusicOverlayLayout,
} from "../motion/domRenderer";
import { drainTypewriterFrame } from "../motion/typewriter";
import {
  EYE_POSES,
  createInitialAnimFlags,
  createInitialSpringState,
  headTargetDeg,
  isSideDock,
  stepAllSprings,
  type BuddyMusicRuntime,
  type EyeMorphState,
  type EyePreset,
  type MotionDomRefs,
  type TypewriterRuntime,
} from "../motion/types";
import { onUiError } from "../utils/log";
import type {
  BuddyState,
  DockEdge,
  LayoutDims,
  ShareStatePayload,
  TabId,
  ThinkingLevel,
} from "../types";

export {
  EYE_POSES,
  headTargetDeg,
  isSideDock,
  stepSpring,
  type BuddyMusicRuntime,
  type EyePose,
  type EyePreset,
  type IdleBehavior,
  type TypewriterRuntime,
} from "../motion/types";

export interface UseBuddyMotionParams {
  setBuddyState: React.Dispatch<React.SetStateAction<BuddyState>>;
  stateRef: React.MutableRefObject<BuddyState>;
  dockEdge: DockEdge;
  dockEdgeRef: React.MutableRefObject<DockEdge>;
  layoutDims: LayoutDims;
  setLayoutDims: React.Dispatch<React.SetStateAction<LayoutDims>>;
  layoutDimsRef: React.MutableRefObject<LayoutDims>;
  thinkingRef: React.MutableRefObject<boolean>;
  thinkingLevelRef: React.MutableRefObject<ThinkingLevel>;
  focusedRef: React.MutableRefObject<boolean>;
  activeTabRef: React.MutableRefObject<TabId>;
  isDraggingRef: React.MutableRefObject<boolean>;
  snapPreviewRef: React.MutableRefObject<DockEdge | null>;
  peekTargetRef: React.MutableRefObject<{ dx: number; dy: number }>;
  shareStateRef: React.MutableRefObject<ShareStatePayload | null>;
  musicRef: React.MutableRefObject<BuddyMusicRuntime>;
  captureTimerRef: React.MutableRefObject<number | null>;
  typewriterRef: React.MutableRefObject<TypewriterRuntime>;
  activeStreamIdRef: React.MutableRefObject<string | null>;
  switchTab: (tab: TabId) => void;
  setRefreshHz: React.Dispatch<React.SetStateAction<number>>;
  onTypewriterFlush: (streamId: string, visibleText: string) => void;
  onTypewriterComplete: () => void;
}

/**
 * Orchestrates Buddy's GPU-composited spring loop, state transitions, and DOM refs.
 * Spring math, DOM/SVG rendering, idle/thinking choreography, and typewriter draining
 * live in dedicated modules under `src/motion/`.
 */
export function useBuddyMotion({
  setBuddyState,
  stateRef,
  dockEdge,
  dockEdgeRef,
  layoutDims,
  setLayoutDims,
  layoutDimsRef,
  thinkingRef,
  thinkingLevelRef,
  focusedRef,
  activeTabRef,
  isDraggingRef,
  snapPreviewRef,
  peekTargetRef,
  shareStateRef,
  musicRef,
  captureTimerRef,
  typewriterRef,
  activeStreamIdRef,
  switchTab,
  setRefreshHz,
  onTypewriterFlush,
  onTypewriterComplete,
}: UseBuddyMotionParams) {
  const callbacksRef = useRef({
    switchTab,
    onTypewriterFlush,
    onTypewriterComplete,
  });
  callbacksRef.current = { switchTab, onTypewriterFlush, onTypewriterComplete };

  const refs: MotionDomRefs = {
    morphLayerRef: useRef<HTMLDivElement | null>(null),
    pillShadowRef: useRef<SVGRectElement | null>(null),
    pillRectRef: useRef<SVGRectElement | null>(null),
    clipBoxRef: useRef<HTMLDivElement | null>(null),
    eyesStageRef: useRef<HTMLDivElement | null>(null),
    facePivotRef: useRef<HTMLDivElement | null>(null),
    eyesPairRef: useRef<HTMLDivElement | null>(null),
    leftEyeShapeRef: useRef<SVGGElement | null>(null),
    rightEyeShapeRef: useRef<SVGGElement | null>(null),
    leftEyeGlowRef: useRef<SVGEllipseElement | null>(null),
    rightEyeGlowRef: useRef<SVGEllipseElement | null>(null),
    leftEyePillRef: useRef<SVGRectElement | null>(null),
    rightEyePillRef: useRef<SVGRectElement | null>(null),
    leftEyeGlintRef: useRef<SVGEllipseElement | null>(null),
    rightEyeGlintRef: useRef<SVGEllipseElement | null>(null),
    leftEyeArcRef: useRef<SVGPathElement | null>(null),
    rightEyeArcRef: useRef<SVGPathElement | null>(null),
    particlesRef: useRef<HTMLDivElement | null>(null),
    particleElsRef: useRef<(HTMLSpanElement | null)[]>([]),
    sleepZRef: useRef<HTMLDivElement | null>(null),
    idleDotsRef: useRef<HTMLDivElement | null>(null),
    musicNoteRef: useRef<HTMLDivElement | null>(null),
    musicEqRef: useRef<HTMLDivElement | null>(null),
    eqBarRefs: useRef<(HTMLSpanElement | null)[]>([]),
  };

  const springRef = useRef(createInitialSpringState());
  const animFlagsRef = useRef(createInitialAnimFlags());
  const eyeMorphRef = useRef<EyeMorphState>({
    cur: { ...EYE_POSES.doze },
    target: { ...EYE_POSES.doze },
  });

  const renderEyeSvg = (type: EyePreset, speed = 10) => {
    eyeMorphRef.current.target = { ...EYE_POSES[type] };
    animFlagsRef.current.eyeSpeed = speed;
  };

  const setCapsuleSizeTarget = (
    horzW: number,
    horzH: number,
    r: number,
    stageBreadth = horzH,
    updateHitbox = true
  ) => {
    const s = springRef.current;
    const side = isSideDock(dockEdgeRef.current);
    s.tw = side ? horzH : horzW;
    s.th = side ? horzW : horzH;
    s.tr = r;
    s.tStageH = side ? layoutDimsRef.current.h_h : stageBreadth;
    s.tStageW = side ? stageBreadth : layoutDimsRef.current.v_w;
    s.tHeadRot = headTargetDeg(dockEdgeRef.current);
    if (updateHitbox) {
      void invoke("update_pill_bounds", {
        width: Math.round(s.tw),
        height: Math.round(s.th),
      }).catch(onUiError("update_pill_bounds"));
    }
  };

  const restStateOrMusic = (): BuddyState =>
    musicRef.current.playing ? "music" : "idle";

  const applyVisualTargets = (next: BuddyState, thinkingOverride?: boolean) => {
    const s = springRef.current;
    const f = animFlagsRef.current;
    const thinking = thinkingOverride ?? thinkingRef.current;

    s.tCapY = 0;
    s.tCapScale = 1;
    s.tCapRot = 0;
    s.teRot = 0;
    s.tesx = 1;
    s.tesy = 1;
    s.tHeadRot = headTargetDeg(dockEdgeRef.current);

    refs.sleepZRef.current?.classList.add("hidden");
    refs.idleDotsRef.current?.classList.add("hidden");
    refs.particlesRef.current?.classList.add("hidden");
    syncMusicOverlayLayout(refs, musicRef.current, next, dockEdgeRef.current);

    if (next === "idle") {
      const sharing = Boolean(shareStateRef.current?.active);
      s.tEyeSize = 26;
      setCapsuleSizeTarget(sharing ? 224 : 152, 42, 21, 42);
      if (!sharing && !f.startupPlayed && f.idleBehavior === "startup_wake") {
        // Preserve initial startup eye wake script (doze -> double-blink open -> glance)
        return;
      }
      f.idleBehavior = sharing ? "look_around" : "settle_drowsy";
      f.idleElapsed = 0;
      f.idleDuration = sharing ? 4.0 : f.wasDrowsy ? 2.6 : 3.2;
      f.idleEyeMode = "open";
      renderEyeSvg("open", sharing ? 9.5 : f.wasDrowsy ? 7.5 : 8.0);
    } else if (next === "sleep") {
      s.tEyeSize = 24;
      setCapsuleSizeTarget(138, 38, 19, 38);
      f.wasDrowsy = true;
      renderEyeSvg("sleep", 4.0);
      refs.sleepZRef.current?.classList.remove("hidden");
    } else if (next === "capture") {
      f.captureElapsed = 0;
      f.capturePhase = "inhale";
      f.wakeKind = "none";
      s.tEyeSize = 26;
      setCapsuleSizeTarget(168, 46, 23, 46, false);
      s.vCapScale = 0.7;
      renderEyeSvg("open", 16.0);
      refs.particlesRef.current?.classList.remove("hidden");
      const side = isSideDock(dockEdgeRef.current);
      void invoke("update_pill_bounds", {
        width: side ? 52 : 176,
        height: side ? 176 : 52,
      }).catch(onUiError("update_pill_bounds"));
    } else if (next === "peek") {
      const sharing = Boolean(shareStateRef.current?.active);
      if (musicRef.current.playing) {
        s.tEyeSize = 26;
        setCapsuleSizeTarget(sharing ? 236 : 204, 48, 24, 48);
        musicRef.current.renderedStyle = musicRef.current.style;
      } else {
        s.tEyeSize = 30;
        setCapsuleSizeTarget(sharing ? 236 : 186, 50, 25, 50);
      }
      if (f.wakeKind === "none") renderEyeSvg("open", 10.0);
    } else if (next === "music") {
      s.tEyeSize = 26;
      setCapsuleSizeTarget(196, 44, 22, 44);
      musicRef.current.renderedStyle = musicRef.current.style;
      if (f.wakeKind === "none") renderEyeSvg("open", 8.5);
    } else if (next === "expanded") {
      const dims = layoutDimsRef.current;
      const side = isSideDock(dockEdgeRef.current);
      s.tw = side ? dims.h_w : dims.v_w;
      s.th = side ? dims.h_h : dims.v_h;
      s.tr = 26;
      s.tEyeSize = side ? 34 : 46;
      s.tStageH = side ? dims.h_h : 108;
      s.tStageW = side ? 64 : dims.v_w;
      if (thinking) {
        renderEyeSvg("thinking", 12.0);
      } else if (f.wakeKind === "none") {
        renderEyeSvg("open", 9.0);
      }
    } else if (next === "stealth") {
      setCapsuleSizeTarget(148, 42, 21, 42, false);
      s.tCapY = 0;
    }
  };

  const transitionTo = (next: BuddyState) => {
    const prev = stateRef.current;
    const f = animFlagsRef.current;

    if (
      (next === "peek" || next === "expanded" || next === "music") &&
      prev !== "expanded" &&
      prev !== "music"
    ) {
      const prevWasSleep = prev === "sleep";
      const prevWasDoze = prev === "idle" && f.idleBehavior === "long_doze";
      if (prevWasSleep) {
        f.wasDrowsy = true;
        f.wakeKind = "from_sleep";
        f.wakeElapsed = 0;
        f.wakeDuration = 0.85;
      } else if (prevWasDoze) {
        f.wasDrowsy = true;
        f.wakeKind = "from_doze";
        f.wakeElapsed = 0;
        f.wakeDuration = 0.62;
      } else if (prev !== "peek") {
        f.wasDrowsy = false;
        f.wakeKind = "none";
      }
    } else if (next === "capture") {
      f.wasDrowsy = false;
      f.wakeKind = "none";
    } else if (next === "idle" && prev === "expanded") {
      f.wakeKind = "none";
      f.wasDrowsy = true;
    } else if (next === "idle" && prev === "peek") {
      f.wakeKind = "none";
    } else if (next === "idle" && prev === "music") {
      f.wakeKind = "none";
      f.wasDrowsy = false;
    }

    stateRef.current = next;
    setBuddyState(next);

    if (next === "expanded" && prev !== "expanded") {
      callbacksRef.current.switchTab("chat");
      void invoke<LayoutDims>("set_expanded", { expanded: true })
        .then((dims) => {
          layoutDimsRef.current = dims;
          setLayoutDims(dims);
          applyVisualTargets("expanded");
        })
        .catch(onUiError("motion"));
    } else if (next !== "expanded" && prev === "expanded") {
      void invoke<LayoutDims>("set_expanded", { expanded: false })
        .then((dims) => {
          layoutDimsRef.current = dims;
          setLayoutDims(dims);
        })
        .catch(onUiError("motion"));
    }

    applyVisualTargets(next);
  };

  const triggerCapture = () => {
    if (stateRef.current === "stealth" || stateRef.current === "expanded") return;
    if (captureTimerRef.current) window.clearTimeout(captureTimerRef.current);
    transitionTo("capture");
    captureTimerRef.current = window.setTimeout(() => {
      if (stateRef.current === "capture") {
        transitionTo(restStateOrMusic());
      }
    }, 1650);
  };

  // 180Hz-ready GPU spring physics loop
  useEffect(() => {
    let rafId = 0;
    let lastTime = performance.now();
    let lastSleepDraw = 0;
    let frameCount = 0;
    let fpsAcc = 0;
    const behaviorCb = { renderEyeSvg, setCapsuleSizeTarget };

    const tick = (now: number) => {
      const st = stateRef.current;
      const s = springRef.current;

      drainTypewriterFrame({
        tw: typewriterRef.current,
        now,
        state: st,
        onFlush: (streamId, visibleText) =>
          callbacksRef.current.onTypewriterFlush(streamId, visibleText),
        onComplete: () => callbacksRef.current.onTypewriterComplete(),
        onClearStream: () => {
          activeStreamIdRef.current = null;
          thinkingRef.current = false;
        },
        onExpandedFinished: () => applyVisualTargets("expanded", false),
      });

      if (st === "stealth" && document.hidden) {
        lastTime = now;
        rafId = requestAnimationFrame(tick);
        return;
      }

      const emCur = eyeMorphRef.current.cur;
      const emTgt = eyeMorphRef.current.target;
      const sleepSettled =
        st === "sleep" &&
        Math.abs(s.w - s.tw) < 0.4 &&
        Math.abs(s.h - s.th) < 0.4 &&
        Math.abs(s.capScale - s.tCapScale) < 0.005 &&
        Math.abs(emCur.arcOp - emTgt.arcOp) < 0.02 &&
        Math.abs(emCur.pillOp - emTgt.pillOp) < 0.02;

      if (sleepSettled && now - lastSleepDraw < 110) {
        rafId = requestAnimationFrame(tick);
        return;
      }
      lastSleepDraw = now;

      const rawDt = (now - lastTime) / 1000;
      lastTime = now;
      const dt = Math.min(rawDt, 0.025);

      frameCount++;
      fpsAcc += rawDt;
      if (fpsAcc >= 0.75) {
        if (st === "expanded" && activeTabRef.current === "settings") {
          setRefreshHz(Math.round(frameCount / fpsAcc));
        }
        frameCount = 0;
        fpsAcc = 0;
      }

      const t = now / 1000;
      const f = animFlagsRef.current;
      const em = eyeMorphRef.current;

      if (st === "idle") {
        stepIdleFrame(s, f, em, refs, shareStateRef.current, t, dt, behaviorCb);
      } else if (st === "sleep") {
        s.tex = 0;
        s.tey = Math.sin(t * 1.2) * 1.4;
        s.tCapScale = 1;
        if (refs.sleepZRef.current) {
          refs.sleepZRef.current.innerHTML = `<span style="opacity:${(0.3 + 0.45 * Math.sin(t * 2.2)).toFixed(2)}">z</span><span style="opacity:${(0.3 + 0.45 * Math.sin(t * 2.2 - 1.1)).toFixed(2)}; font-size:9px; margin-left:1px">Z</span>`;
        }
      } else if (st === "capture") {
        stepCaptureFrame(s, f, refs, dt, behaviorCb);
      } else if (st === "peek") {
        const dock = dockEdgeRef.current;
        const rawDx = peekTargetRef.current.dx;
        const rawDy = peekTargetRef.current.dy;
        const localDx = dock === "left" ? rawDy : dock === "right" ? -rawDy : rawDx;
        const localDy = dock === "left" ? -rawDx : dock === "right" ? rawDx : rawDy;

        if (musicRef.current.playing) {
          stepWakeProgress(f, em, dt);
          const punch = stepMusicOverlayFrame(refs, musicRef.current, dt, false);
          const m = musicRef.current;
          s.tex = localDx * 0.85 + Math.sin(m.phase) * 1.8;
          s.tey = localDy * 0.8 + punch * 2.0;
          s.teRot = Math.sin(m.phase) * 3.5;
          s.tCapRot = rawDx * 0.3;
          s.tCapScale = 1 + punch * 0.014;
        } else {
          const wakeP = stepWakeProgress(f, em, dt);
          const gazeBlend = 0.25 + wakeP * 0.75;
          s.tex = localDx * gazeBlend;
          s.tey = localDy * gazeBlend;
          s.teRot = 0;
          s.tCapRot =
            wakeP < 0.5 && f.wakeKind === "from_sleep"
              ? -1.6 * (1 - wakeP * 2)
              : rawDx * 0.42;
        }
      } else if (st === "music") {
        stepWakeProgress(f, em, dt);
        const m = musicRef.current;
        const punch = stepMusicOverlayFrame(refs, m, dt, false);
        s.tex = Math.sin(m.phase) * 3.2;
        s.tey = punch * 2.6 + Math.sin(m.phase * 2.0) * 0.8;
        s.teRot = Math.sin(m.phase) * 4.2;
        s.tesx = 1;
        s.tesy = 1;
        s.tCapScale = 1 + punch * 0.015;
        s.tCapRot = 0;
      } else if (st === "stealth") {
        s.tex = 0;
        s.tey = 0;
        s.tCapRot = 0;
        s.tCapScale = 1;
      } else if (st === "expanded") {
        const m = musicRef.current;
        const punch = m.playing ? stepMusicOverlayFrame(refs, m, dt, true) : 0;
        stepExpandedFrame(
          s,
          f,
          em,
          refs,
          m,
          punch,
          thinkingRef.current,
          thinkingLevelRef.current,
          focusedRef.current,
          t,
          dt
        );
      }

      if (
        !(st === "idle" && f.idleBehavior === "wink_play") &&
        !(st === "expanded" && (thinkingRef.current || f.winkProgress > 0))
      ) {
        if (refs.leftEyeShapeRef.current && refs.rightEyeShapeRef.current) {
          refs.leftEyeShapeRef.current.style.transform = "";
          refs.rightEyeShapeRef.current.style.transform = "";
          refs.leftEyeShapeRef.current.style.opacity = "1";
          refs.rightEyeShapeRef.current.style.opacity = "1";
        }
      }

      const eAlpha = Math.min(1, dt * f.eyeSpeed);
      em.cur.pillW += (em.target.pillW - em.cur.pillW) * eAlpha;
      em.cur.pillH += (em.target.pillH - em.cur.pillH) * eAlpha;
      em.cur.pillOp += (em.target.pillOp - em.cur.pillOp) * eAlpha;
      em.cur.glintOp += (em.target.glintOp - em.cur.glintOp) * eAlpha;
      em.cur.arcBend += (em.target.arcBend - em.cur.arcBend) * eAlpha;
      em.cur.arcOp += (em.target.arcOp - em.cur.arcOp) * eAlpha;
      em.cur.glowOp += (em.target.glowOp - em.cur.glowOp) * eAlpha;
      em.cur.isHappyGreen = em.target.isHappyGreen;
      applyEyePoseAttributes(refs, em.cur);

      stepBlink(s, f, st, thinkingRef.current, dt);

      if (isDraggingRef.current && snapPreviewRef.current) {
        const sp = snapPreviewRef.current;
        s.tex = sp === "left" ? -5.5 : sp === "right" ? 5.5 : 0;
        s.tey = sp === "top" ? -3.5 : sp === "bottom" ? 3.5 : 0;
      }

      stepAllSprings(s, dt);

      const dims = layoutDimsRef.current;
      const dock = dockEdgeRef.current;
      applyPillLayoutGeometry(refs, s, dims, dock);
      applyFrameTransforms(refs, s, st, dock);

      rafId = requestAnimationFrame(tick);
    };

    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, []);

  useLayoutEffect(() => {
    applyPillLayoutGeometry(refs, springRef.current, layoutDims, dockEdge);
  }, [layoutDims, dockEdge]);

  const snapSpringsToTargets = () => {
    const s = springRef.current;
    s.w = s.tw;
    s.vw = 0;
    s.h = s.th;
    s.vh = 0;
    s.r = s.tr;
    s.vr = 0;
    s.stageW = s.tStageW;
    s.vStageW = 0;
    s.stageH = s.tStageH;
    s.vStageH = 0;
    s.capScale = 1;
    s.vCapScale = 0;
    s.capY = 0;
    s.vCapY = 0;
    s.capRot = 0;
    s.vCapRot = 0;
    applyPillLayoutGeometry(refs, s, layoutDimsRef.current, dockEdgeRef.current);
  };

  return {
    refs,
    springRef,
    renderEyeSvg,
    restStateOrMusic,
    applyVisualTargets,
    snapSpringsToTargets,
    transitionTo,
    triggerCapture,
  };
}
