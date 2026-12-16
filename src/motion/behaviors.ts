import type { BuddyState, DockEdge, ShareStatePayload, ThinkingLevel } from "../types";
import {
  EYE_POSES,
  isSideDock,
  type AnimFlags,
  type BuddyMusicRuntime,
  type EyeMorphState,
  type EyePreset,
  type IdleBehavior,
  type MotionDomRefs,
  type SpringState,
} from "./types";

export interface BehaviorCallbacks {
  renderEyeSvg: (type: EyePreset, speed?: number) => void;
  setCapsuleSizeTarget: (
    horzW: number,
    horzH: number,
    r: number,
    stageBreadth?: number,
    updateHitbox?: boolean
  ) => void;
}

export function pickNextIdleBehavior(
  prev: IdleBehavior,
  f: AnimFlags,
  s: SpringState,
  refs: MotionDomRefs,
  cb: BehaviorCallbacks
): void {
  const pool: { kind: IdleBehavior; weight: number; min: number; max: number }[] = [
    { kind: "long_doze", weight: 36, min: 7.5, max: 13.5 },
    { kind: "eavesdrop", weight: 16, min: 2.8, max: 4.4 },
    { kind: "daydream_dots", weight: 14, min: 3.0, max: 4.5 },
    { kind: "look_around", weight: 14, min: 2.6, max: 4.0 },
    { kind: "yawn", weight: 10, min: 2.2, max: 2.8 },
    { kind: "wink_play", weight: 6, min: 1.6, max: 2.2 },
    {
      kind: "startled_wake",
      weight: prev === "long_doze" ? 20 : 4,
      min: 1.2,
      max: 1.8,
    },
  ];
  const candidates = pool.filter((p) => p.kind !== prev);
  const total = candidates.reduce((sum, c) => sum + c.weight, 0);
  let r = Math.random() * total;
  let chosen = candidates[0];
  for (const c of candidates) {
    r -= c.weight;
    if (r <= 0) {
      chosen = c;
      break;
    }
  }
  f.idleBehavior = chosen.kind;
  f.idleElapsed = 0;
  f.idleDuration = chosen.min + Math.random() * (chosen.max - chosen.min);
  f.idleDir = Math.random() < 0.5 ? -1 : 1;

  refs.idleDotsRef.current?.classList.add("hidden");
  refs.mouthSvgRef.current?.classList.add("hidden");
  s.tCapRot = 0;
  s.tesx = 1;
  s.tesy = 1;

  if (chosen.kind === "long_doze") {
    f.idleEyeMode = "doze";
    cb.renderEyeSvg("doze", 4.5);
    cb.setCapsuleSizeTarget(152, 42, 21, 42);
  } else if (chosen.kind === "yawn") {
    f.idleEyeMode = "doze";
    cb.renderEyeSvg("doze", 7.0);
    refs.mouthSvgRef.current?.classList.remove("hidden");
    if (refs.mouthShapeRef.current) refs.mouthShapeRef.current.innerHTML = "";
    cb.setCapsuleSizeTarget(152, 60, 21, 60);
  } else {
    f.idleEyeMode = "open";
    cb.renderEyeSvg("open", chosen.kind === "startled_wake" ? 16.0 : 8.5);
    cb.setCapsuleSizeTarget(152, 44, 21, 44);
    if (chosen.kind === "daydream_dots" && refs.idleDotsRef.current) {
      refs.idleDotsRef.current.style.top = "";
      refs.idleDotsRef.current.style.transform = "";
      refs.idleDotsRef.current.classList.remove("hidden");
    }
    if (chosen.kind === "startled_wake") {
      s.vCapScale = 1.4;
    }
  }
}

export function stepWakeProgress(f: AnimFlags, em: EyeMorphState, dt: number): number {
  if (f.wakeKind === "none") return 1;
  f.wakeElapsed += dt;
  const p = Math.min(1, f.wakeElapsed / f.wakeDuration);
  if (f.wakeKind === "from_sleep") {
    if (p < 0.42) {
      em.target = { ...EYE_POSES.doze, pillH: 8.5 };
      f.eyeSpeed = 7.5;
    } else {
      em.target = { ...EYE_POSES.open };
      f.eyeSpeed = 5.2;
    }
  } else if (p < 0.28) {
    em.target = { ...EYE_POSES.doze, pillH: 14 };
    f.eyeSpeed = 6.5;
  } else {
    em.target = { ...EYE_POSES.open };
    f.eyeSpeed = 5.8;
  }
  if (p >= 1) {
    f.wakeKind = "none";
    f.eyeSpeed = 9.0;
  }
  return p;
}

export function stepIdleFrame(
  s: SpringState,
  f: AnimFlags,
  em: EyeMorphState,
  refs: MotionDomRefs,
  liveShare: ShareStatePayload | null,
  t: number,
  dt: number,
  cb: BehaviorCallbacks
): void {
  if (liveShare?.active) {
    f.idleEyeMode = "open";
    if (liveShare.analyzing) {
      em.target = { ...EYE_POSES.open, pillH: 8.2, glintOp: 0, glowOp: 0 };
      f.eyeSpeed = 12.0;
      s.tex = Math.sin(t * 2.8) * 3.0;
      s.tey = 1.2;
    } else {
      em.target = { ...EYE_POSES.open };
      f.eyeSpeed = 7.5;
      s.tex = Math.sin(t * 0.75) * 4.2;
      s.tey = 1.6 + Math.sin(t * 0.42) * 0.8;
    }
    s.tCapScale = 1;
    s.tCapRot = 0;
    return;
  }

  f.idleElapsed += dt;
  if (f.idleElapsed >= f.idleDuration) {
    if (f.idleBehavior === "settle_drowsy") {
      f.idleBehavior = "long_doze";
      f.idleElapsed = 0;
      f.idleDuration = 8.0 + Math.random() * 5.0;
      f.idleEyeMode = "doze";
      cb.renderEyeSvg("doze", 4.5);
      cb.setCapsuleSizeTarget(152, 42, 21, 42);
    } else {
      pickNextIdleBehavior(f.idleBehavior, f, s, refs, cb);
    }
  }

  const el = f.idleElapsed;
  const dur = f.idleDuration;
  const kind = f.idleBehavior;

  if (kind === "settle_drowsy") {
    const p = Math.min(1, el / dur);
    s.tex = Math.sin(t * 0.8) * (1 - p) * 1.8;
    s.tey = p * 1.4;
    s.tCapScale = 1 + Math.sin(t * 1.4) * 0.01;
    s.tCapRot = 0;
    if (p > 0.42) {
      f.idleEyeMode = "doze";
      em.target = { ...EYE_POSES.doze };
      f.eyeSpeed = 3.2;
    } else {
      f.idleEyeMode = "open";
      em.target = { ...EYE_POSES.open };
      f.eyeSpeed = 6.0;
    }
  } else if (kind === "long_doze") {
    const nodCycle = (el * 0.45) % 1;
    const nodDrop =
      nodCycle > 0.78 ? Math.sin(((nodCycle - 0.78) / 0.22) * Math.PI) * 3.8 : 0;
    s.tex = Math.sin(t * 0.7) * 0.8;
    s.tey = 1.4 + nodDrop;
    s.tCapScale = 1 + Math.sin(t * 1.2) * 0.012;
    s.tCapRot = nodDrop > 1.5 ? f.idleDir * 1.4 : 0;
  } else if (kind === "startled_wake") {
    const p = el / dur;
    s.tex = p < 0.35 ? -4.2 * f.idleDir : p < 0.7 ? 4.2 * f.idleDir : 0;
    s.tey = -1.2;
    s.tCapScale = p < 0.25 ? 1.04 : 1.0;
    s.tCapRot = 0;
  } else if (kind === "daydream_dots") {
    s.tex = -5.0;
    s.tey = -2.4;
    s.tCapScale = 1;
    s.tCapRot = -1.5;
    if (refs.idleDotsRef.current) {
      refs.idleDotsRef.current.textContent = ".".repeat(1 + Math.floor((t * 2.4) % 3));
    }
  } else if (kind === "eavesdrop") {
    s.tex = 4.6 * f.idleDir;
    s.tey = 3.2;
    s.tCapRot = 3.2 * f.idleDir;
    s.tCapScale = 1.015;
  } else if (kind === "yawn") {
    const p = Math.min(1, el / dur);
    const curve =
      p < 0.35
        ? Math.sin((p / 0.35) * (Math.PI / 2))
        : p < 0.65
        ? 1.0 - Math.sin(((p - 0.35) / 0.3) * Math.PI) * 0.08
        : Math.cos(((p - 0.65) / 0.35) * (Math.PI / 2));
    const eased = Math.max(0, curve);
    const rx = 1.5 + eased * 4.0;
    const ry = 1.5 + eased * 6.0;
    if (refs.mouthShapeRef.current) {
      refs.mouthShapeRef.current.innerHTML = `<ellipse cx="18" cy="12" rx="${rx.toFixed(1)}" ry="${ry.toFixed(1)}" fill="#ffffff" opacity="${(eased * 0.92).toFixed(2)}" />`;
    }
    s.tex = 0;
    s.tey = -7.5 * eased;
    s.tesy = 1 - eased * 0.45;
    s.tesx = 1 + eased * 0.1;
    s.tCapScale = 1 + eased * 0.03;
    s.tCapRot = -1.2 * eased;
  } else if (kind === "look_around") {
    const p = el / dur;
    s.tex = p < 0.33 ? -5.5 * f.idleDir : p < 0.66 ? 5.5 * f.idleDir : 0;
    s.tey = Math.sin(p * Math.PI * 2) * 1.4;
    s.tCapRot = s.tex * 0.35;
    s.tCapScale = 1;
  } else if (kind === "wink_play") {
    const p = Math.min(1, el / dur);
    const w = p > 0.2 && p < 0.75 ? Math.sin(((p - 0.2) / 0.55) * Math.PI) : 0;
    if (refs.leftEyeShapeRef.current) {
      refs.leftEyeShapeRef.current.style.transform = `scaleY(${Math.max(0.1, 1 - w * 0.9).toFixed(2)})`;
    }
    s.tex = 1.8 * f.idleDir;
    s.tey = -0.5;
    s.tCapRot = 2.6 * f.idleDir * w;
    s.tCapScale = 1 + w * 0.025;
  }
}

export function stepCaptureFrame(
  s: SpringState,
  f: AnimFlags,
  refs: MotionDomRefs,
  dockEdge: DockEdge,
  dt: number,
  cb: BehaviorCallbacks
): void {
  f.captureElapsed += dt;
  if (f.captureElapsed < 0.48) {
    const p = Math.min(1, f.captureElapsed / 0.48);
    const easeIn = p * p * (3 - 2 * p);
    const openAmt = Math.sin(p * Math.PI);
    const rx = 2.5 + openAmt * 3.8;
    const ry = 2.5 + openAmt * 4.4;
    if (refs.mouthShapeRef.current) {
      refs.mouthShapeRef.current.innerHTML = `<ellipse cx="18" cy="11" rx="${rx.toFixed(1)}" ry="${ry.toFixed(1)}" fill="#ffffff" opacity="${(0.65 + openAmt * 0.35).toFixed(2)}" />`;
    }
    const inv = 1 - easeIn;
    const swirl = Math.sin(p * Math.PI * 1.5) * 6 * inv;
    const cx = (refs.facePivotRef.current?.clientWidth || 176) / 2;
    const offsets: [number, number][] = [
      [cx - 3 - inv * 54, 38 - inv * 12 + swirl],
      [cx + inv * 54, 38 - inv * 10 - swirl],
      [cx - 2 - inv * 32, 42 + inv * 18],
      [cx + 3 + inv * 34, 42 + inv * 16],
      [cx + swirl * 0.4, 40 + inv * 22],
    ];
    offsets.forEach(([ox, oy], idx) => {
      const el = refs.particleElsRef.current[idx];
      if (el) {
        el.style.left = `${ox.toFixed(1)}px`;
        el.style.top = `${oy.toFixed(1)}px`;
        el.style.opacity = `${(inv * 0.92).toFixed(2)}`;
      }
    });
    s.tex = 0;
    s.tey = -5 * openAmt;
    s.tesx = 1.05;
    s.tesy = 1.05;
    s.tCapRot = 0;
  } else if (f.capturePhase === "inhale") {
    f.capturePhase = "swallow";
    refs.particlesRef.current?.classList.add("hidden");
    refs.mouthSvgRef.current?.classList.add("hidden");
    cb.renderEyeSvg("happy", 14.0);
    if (!isSideDock(dockEdge)) {
      refs.captureToastRef.current?.classList.remove("hidden");
      refs.captureToastRef.current?.classList.add("flex");
      cb.setCapsuleSizeTarget(258, 44, 22, 44, false);
    } else {
      cb.setCapsuleSizeTarget(176, 42, 21, 42, false);
    }
    s.tey = 0;
    s.vCapScale = -1.8;
    s.tCapRot = 0;
    s.tesx = 1;
    s.tesy = 1;
  }
}

export function stepExpandedFrame(
  s: SpringState,
  f: AnimFlags,
  em: EyeMorphState,
  refs: MotionDomRefs,
  music: BuddyMusicRuntime,
  punch: number,
  thinking: boolean,
  thinkingLevel: ThinkingLevel,
  focused: boolean,
  t: number,
  dt: number
): void {
  s.tCapRot = 0;
  s.tCapScale = 1;

  if (thinking) {
    s.teRot = 0;
    const setEyePulse = (scalePulse: number, opacityPulse: number) => {
      if (refs.leftEyeShapeRef.current && refs.rightEyeShapeRef.current) {
        refs.leftEyeShapeRef.current.style.transform = `scale(${scalePulse.toFixed(3)})`;
        refs.rightEyeShapeRef.current.style.transform = `scale(${scalePulse.toFixed(3)})`;
        refs.leftEyeShapeRef.current.style.opacity = opacityPulse.toFixed(2);
        refs.rightEyeShapeRef.current.style.opacity = opacityPulse.toFixed(2);
      }
    };

    if (thinkingLevel === "off") {
      em.target = { ...EYE_POSES.open };
      f.eyeSpeed = 14.0;
      s.tex = 0;
      s.tey = 0.8;
      refs.idleDotsRef.current?.classList.add("hidden");
      setEyePulse(1, 1);
      if (refs.leftEyeShapeRef.current && refs.rightEyeShapeRef.current) {
        refs.leftEyeShapeRef.current.style.transform = "";
        refs.rightEyeShapeRef.current.style.transform = "";
      }
    } else if (thinkingLevel === "low") {
      em.target = { ...EYE_POSES.open, glowOp: 0.08 };
      f.eyeSpeed = 10.0;
      s.tex = Math.sin(t * 1.1) * 1.8;
      s.tey = -1.2;
      refs.idleDotsRef.current?.classList.add("hidden");
      const breath = 0.5 + 0.5 * Math.sin(t * 2.8);
      setEyePulse(0.97 + breath * 0.06, 0.82 + breath * 0.18);
    } else if (thinkingLevel === "high") {
      em.target = { ...EYE_POSES.open, pillW: 27, pillH: 27, glowOp: 0.3 };
      f.eyeSpeed = 9.0;
      s.tex = Math.sin(t * 2.3) * 4.4;
      s.tey = -1.4;
      s.teRot = Math.sin(t * 1.15) * 1.6;
      const breath = 0.5 + 0.5 * Math.sin(t * 5.2);
      refs.idleDotsRef.current?.classList.add("hidden");
      setEyePulse(0.91 + breath * 0.16, 0.58 + breath * 0.42);
    } else if (thinkingLevel === "max") {
      em.target = { ...EYE_POSES.open, pillW: 28, pillH: 24, glowOp: 0.48 };
      f.eyeSpeed = 9.0;
      const stepIdx = Math.floor(t / 0.85) % 4;
      const branchTargets: [number, number][] = [
        [-4.8, -3.2],
        [4.8, -3.2],
        [-2.2, 1.6],
        [2.2, -2.0],
      ];
      s.tex = branchTargets[stepIdx][0];
      s.tey = branchTargets[stepIdx][1];
      s.teRot = Math.sin(t * 1.8) * 2.2;
      const breath = 0.5 + 0.5 * Math.sin(t * 6.0);
      if (refs.idleDotsRef.current) {
        refs.idleDotsRef.current.classList.remove("hidden");
        refs.idleDotsRef.current.style.top = "26px";
        refs.idleDotsRef.current.style.transform = "translateX(56px)";
        refs.idleDotsRef.current.textContent = ".".repeat(1 + (Math.floor(t * 3.0) % 3));
      }
      setEyePulse(0.9 + breath * 0.18, 0.54 + breath * 0.46);
    } else {
      em.target = { ...EYE_POSES.thinking };
      f.eyeSpeed = 10.0;
      s.tex = Math.sin(t * 1.6) * 2.8;
      s.tey = -2.0 + Math.cos(t * 2.2) * 1.0;
      refs.idleDotsRef.current?.classList.add("hidden");
      const breath = 0.5 + 0.5 * Math.sin(t * 4.5);
      setEyePulse(0.94 + breath * 0.12, 0.62 + breath * 0.38);
    }
    return;
  }

  refs.idleDotsRef.current?.classList.add("hidden");
  if (refs.leftEyeShapeRef.current && refs.rightEyeShapeRef.current) {
    refs.leftEyeShapeRef.current.style.transform = "";
    refs.rightEyeShapeRef.current.style.transform = "";
    refs.leftEyeShapeRef.current.style.opacity = "1";
    refs.rightEyeShapeRef.current.style.opacity = "1";
  }
  stepWakeProgress(f, em, dt);
  if (focused) {
    s.tex = Math.sin(t * 2.4) * 4.2;
    s.tey = 8.5 + (music.playing ? punch * 1.6 : 0);
    s.teRot = music.playing ? Math.sin(music.phase) * 2.2 : 0;
  } else if (music.playing) {
    s.tex = Math.sin(music.phase) * 4.8;
    s.tey = punch * 3.0 + Math.cos(music.phase * 2.0) * 1.0;
    s.teRot = Math.sin(music.phase) * 4.8;
    s.tesx = 1;
    s.tesy = 1;
  } else {
    s.teRot = 0;
    s.tex = Math.sin(t * 0.7) * 2.4;
    s.tey = Math.cos(t * 0.5) * 1.2;
    f.winkTimer += dt;
    if (f.winkTimer > 6.5) {
      f.winkProgress += dt * 5.5;
      const w = Math.sin(f.winkProgress * Math.PI);
      if (refs.leftEyeShapeRef.current) {
        refs.leftEyeShapeRef.current.style.transform = `scaleY(${Math.max(0.1, 1 - w * 0.9).toFixed(2)})`;
      }
      if (f.winkProgress >= 1) {
        f.winkProgress = 0;
        f.winkTimer = 0;
        if (refs.leftEyeShapeRef.current) refs.leftEyeShapeRef.current.style.transform = "";
      }
    }
  }
}

export function stepBlink(
  s: SpringState,
  f: AnimFlags,
  st: BuddyState,
  thinking: boolean,
  dt: number
): void {
  if (
    f.wakeKind === "none" &&
    ((st === "expanded" && !thinking) ||
      st === "peek" ||
      st === "music" ||
      (st === "idle" && f.idleEyeMode === "open" && f.idleBehavior !== "wink_play"))
  ) {
    f.blinkTimer += dt;
    if (f.blinkTimer >= f.nextBlinkAt) {
      f.blinkProgress = 0.001;
      f.blinkTimer = 0;
      f.nextBlinkAt = 2.6 + Math.random() * 2.8;
    }
    if (f.blinkProgress > 0) {
      f.blinkProgress += dt * 7.5;
      const b = Math.sin(f.blinkProgress * Math.PI);
      s.tesy = Math.max(0.08, 1 - b * 0.92);
      s.tesx = 1 + b * 0.12;
      if (f.blinkProgress >= 1) {
        f.blinkProgress = 0;
        s.tesy = 1;
        s.tesx = 1;
      }
    }
  }
}
