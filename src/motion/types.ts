import type React from "react";
import type { DockEdge, MusicStyle } from "../types";

export type IdleBehavior =
  | "startup_wake"
  | "long_doze"
  | "settle_drowsy"
  | "startled_wake"
  | "daydream_dots"
  | "eavesdrop"
  | "look_around"
  | "wink_play"
  | "double_blink"
  | "head_tilt";

export type EyePreset =
  | "open"
  | "squeeze"
  | "doze"
  | "sleep"
  | "happy"
  | "lofi"
  | "pop"
  | "edm"
  | "thinking";

export interface EyePose {
  pillW: number;
  pillH: number;
  pillOp: number;
  glintOp: number;
  arcBend: number; // + = closed sleep U-curve, - = happy/pop ^-curve
  arcOp: number;
  glowOp: number;
  isHappyGreen: boolean;
}

export const EYE_POSES: Record<EyePreset, EyePose> = {
  open: {
    pillW: 26,
    pillH: 34,
    pillOp: 1,
    glintOp: 0.45,
    arcBend: 0,
    arcOp: 0,
    glowOp: 0.08,
    isHappyGreen: false,
  },
  squeeze: {
    pillW: 29,
    pillH: 6,
    pillOp: 0.15,
    glintOp: 0,
    arcBend: -9,
    arcOp: 0.88,
    glowOp: 0.05,
    isHappyGreen: false,
  },
  thinking: {
    pillW: 26,
    pillH: 34,
    pillOp: 1,
    glintOp: 0.48,
    arcBend: 0,
    arcOp: 0,
    glowOp: 0.24,
    isHappyGreen: false,
  },
  lofi: {
    pillW: 29,
    pillH: 15,
    pillOp: 0.96,
    glintOp: 0.34,
    arcBend: 0,
    arcOp: 0,
    glowOp: 0.12,
    isHappyGreen: false,
  },
  doze: {
    pillW: 30,
    pillH: 9.5,
    pillOp: 0.92,
    glintOp: 0.12,
    arcBend: 0,
    arcOp: 0,
    glowOp: 0.04,
    isHappyGreen: false,
  },
  edm: {
    pillW: 26,
    pillH: 31,
    pillOp: 1,
    glintOp: 0.55,
    arcBend: 0,
    arcOp: 0,
    glowOp: 0.38,
    isHappyGreen: false,
  },
  sleep: {
    pillW: 30,
    pillH: 7,
    pillOp: 0,
    glintOp: 0,
    arcBend: 11,
    arcOp: 0.65,
    glowOp: 0,
    isHappyGreen: false,
  },
  pop: {
    pillW: 28,
    pillH: 8,
    pillOp: 0,
    glintOp: 0,
    arcBend: -15,
    arcOp: 0.96,
    glowOp: 0.14,
    isHappyGreen: false,
  },
  happy: {
    pillW: 28,
    pillH: 8,
    pillOp: 0,
    glintOp: 0,
    arcBend: -15,
    arcOp: 1.0,
    glowOp: 0.18,
    isHappyGreen: false,
  },
};

export interface BuddyMusicRuntime {
  playing: boolean;
  style: MusicStyle;
  bass: number;
  mid: number;
  high: number;
  beatImpulse: number;
  renderedStyle: MusicStyle;
  eqHeights: number[];
  phase: number;
}

export interface TypewriterRuntime {
  streamId: string | null;
  chars: string[];
  shownLen: number;
  streamDone: boolean;
  acc: number;
  lastTick: number;
}

export interface SpringState {
  w: number; vw: number; tw: number;
  h: number; vh: number; th: number;
  r: number; vr: number; tr: number;
  ex: number; vex: number; tex: number;
  ey: number; vey: number; tey: number;
  eRot: number; veRot: number; teRot: number;
  esx: number; vesx: number; tesx: number;
  esy: number; vesy: number; tesy: number;
  capScale: number; vCapScale: number; tCapScale: number;
  capY: number; vCapY: number; tCapY: number;
  capRot: number; vCapRot: number; tCapRot: number;
  eyeSize: number; vEyeSize: number; tEyeSize: number;
  stageH: number; vStageH: number; tStageH: number;
  stageW: number; vStageW: number; tStageW: number;
  headRot: number; vHeadRot: number; tHeadRot: number;
}

export interface AnimFlags {
  captureElapsed: number;
  capturePhase: "inhale" | "swallow";
  idleBehavior: IdleBehavior;
  idleElapsed: number;
  idleDuration: number;
  idleDir: number;
  idleEyeMode: "doze" | "open" | "sleep";
  blinkTimer: number;
  nextBlinkAt: number;
  blinkProgress: number;
  winkTimer: number;
  winkProgress: number;
  wasDrowsy: boolean;
  wakeKind: "none" | "from_sleep" | "from_doze";
  wakeElapsed: number;
  wakeDuration: number;
  eyeSpeed: number;
  startupPlayed: boolean;
}

export interface EyeMorphState {
  cur: EyePose;
  target: EyePose;
}

export interface MotionDomRefs {
  morphLayerRef: React.MutableRefObject<HTMLDivElement | null>;
  pillShadowRef: React.MutableRefObject<SVGRectElement | null>;
  pillRectRef: React.MutableRefObject<SVGRectElement | null>;
  clipBoxRef: React.MutableRefObject<HTMLDivElement | null>;
  eyesStageRef: React.MutableRefObject<HTMLDivElement | null>;
  facePivotRef: React.MutableRefObject<HTMLDivElement | null>;
  eyesPairRef: React.MutableRefObject<HTMLDivElement | null>;
  leftEyeShapeRef: React.MutableRefObject<SVGGElement | null>;
  rightEyeShapeRef: React.MutableRefObject<SVGGElement | null>;
  leftEyeGlowRef: React.MutableRefObject<SVGEllipseElement | null>;
  rightEyeGlowRef: React.MutableRefObject<SVGEllipseElement | null>;
  leftEyePillRef: React.MutableRefObject<SVGRectElement | null>;
  rightEyePillRef: React.MutableRefObject<SVGRectElement | null>;
  leftEyeGlintRef: React.MutableRefObject<SVGEllipseElement | null>;
  rightEyeGlintRef: React.MutableRefObject<SVGEllipseElement | null>;
  leftEyeArcRef: React.MutableRefObject<SVGPathElement | null>;
  rightEyeArcRef: React.MutableRefObject<SVGPathElement | null>;
  particlesRef: React.MutableRefObject<HTMLDivElement | null>;
  particleElsRef: React.MutableRefObject<(HTMLSpanElement | null)[]>;
  sleepZRef: React.MutableRefObject<HTMLDivElement | null>;
  idleDotsRef: React.MutableRefObject<HTMLDivElement | null>;
  musicNoteRef: React.MutableRefObject<HTMLDivElement | null>;
  musicEqRef: React.MutableRefObject<HTMLDivElement | null>;
  eqBarRefs: React.MutableRefObject<(HTMLSpanElement | null)[]>;
}

export function createInitialSpringState(): SpringState {
  return {
    w: 152, vw: 0, tw: 152,
    h: 42, vh: 0, th: 42,
    r: 21, vr: 0, tr: 21,
    ex: 0, vex: 0, tex: 0,
    ey: 0, vey: 0, tey: 0,
    eRot: 0, veRot: 0, teRot: 0,
    esx: 1, vesx: 0, tesx: 1,
    esy: 1, vesy: 0, tesy: 1,
    capScale: 1, vCapScale: 0, tCapScale: 1,
    capY: 0, vCapY: 0, tCapY: 0,
    capRot: 0, vCapRot: 0, tCapRot: 0,
    eyeSize: 26, vEyeSize: 0, tEyeSize: 26,
    stageH: 42, vStageH: 0, tStageH: 42,
    stageW: 42, vStageW: 0, tStageW: 42,
    headRot: 0, vHeadRot: 0, tHeadRot: 0,
  };
}

export function createInitialAnimFlags(): AnimFlags {
  return {
    captureElapsed: 0,
    capturePhase: "inhale",
    idleBehavior: "startup_wake",
    idleElapsed: 0,
    idleDuration: 2.2,
    idleDir: 1,
    idleEyeMode: "doze",
    blinkTimer: 0,
    nextBlinkAt: 2.8,
    blinkProgress: 0,
    winkTimer: 0,
    winkProgress: 0,
    wasDrowsy: true,
    wakeKind: "none",
    wakeElapsed: 0,
    wakeDuration: 0.65,
    eyeSpeed: 10,
    startupPlayed: false,
  };
}

export function stepSpring(
  val: number,
  vel: number,
  target: number,
  stiffness: number,
  damping: number,
  dt: number
): [number, number] {
  const force = (target - val) * stiffness;
  const accel = force - vel * damping;
  const nextVel = vel + accel * dt;
  const nextVal = val + nextVel * dt;
  return [nextVal, nextVel];
}

export function stepAllSprings(s: SpringState, dt: number): void {
  [s.w, s.vw] = stepSpring(s.w, s.vw, s.tw, 420, 34, dt);
  [s.h, s.vh] = stepSpring(s.h, s.vh, s.th, 420, 34, dt);
  [s.r, s.vr] = stepSpring(s.r, s.vr, s.tr, 420, 34, dt);
  [s.stageH, s.vStageH] = stepSpring(s.stageH, s.vStageH, s.tStageH, 420, 34, dt);
  [s.stageW, s.vStageW] = stepSpring(s.stageW, s.vStageW, s.tStageW, 420, 34, dt);
  [s.headRot, s.vHeadRot] = stepSpring(s.headRot, s.vHeadRot, s.tHeadRot, 340, 26, dt);
  [s.ex, s.vex] = stepSpring(s.ex, s.vex, s.tex, 260, 22, dt);
  [s.ey, s.vey] = stepSpring(s.ey, s.vey, s.tey, 260, 22, dt);
  [s.eRot, s.veRot] = stepSpring(s.eRot, s.veRot, s.teRot, 240, 20, dt);
  [s.esx, s.vesx] = stepSpring(s.esx, s.vesx, s.tesx, 380, 24, dt);
  [s.esy, s.vesy] = stepSpring(s.esy, s.vesy, s.tesy, 380, 24, dt);
  [s.capScale, s.vCapScale] = stepSpring(s.capScale, s.vCapScale, s.tCapScale, 340, 22, dt);
  [s.capY, s.vCapY] = stepSpring(s.capY, s.vCapY, s.tCapY, 240, 24, dt);
  [s.capRot, s.vCapRot] = stepSpring(s.capRot, s.vCapRot, s.tCapRot, 260, 22, dt);
  [s.eyeSize, s.vEyeSize] = stepSpring(s.eyeSize, s.vEyeSize, s.tEyeSize, 400, 32, dt);
}

export function isSideDock(edge: DockEdge): boolean {
  return edge === "left" || edge === "right";
}

export function headTargetDeg(edge: DockEdge): number {
  return edge === "left" ? 90 : edge === "right" ? -90 : 0;
}
