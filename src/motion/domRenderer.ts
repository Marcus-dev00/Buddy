import type { BuddyState, DockEdge, LayoutDims } from "../types";
import {
  isSideDock,
  type BuddyMusicRuntime,
  type EyePose,
  type MotionDomRefs,
  type SpringState,
} from "./types";

/** Applies parametric eye pose attributes directly to SVG elements (zero React re-renders). */
export function applyEyePoseAttributes(refs: MotionDomRefs, pose: EyePose): void {
  const px = 22 - pose.pillW / 2;
  const py = 22 - pose.pillH / 2;
  const prx = Math.min(pose.pillW / 2, pose.pillH / 2);
  const pillFill = pose.isHappyGreen ? "#6ee7b7" : "#ffffff";
  const arcStroke = pose.isHappyGreen ? "#6ee7b7" : "#ffffff";
  const glintCy = Math.max(10, py + pose.pillH * 0.28);
  const glintRy = Math.min(4.5, Math.max(0.8, pose.pillH * 0.14));
  const glintFade = Math.min(1, Math.max(0, (pose.pillH - 7) / 14));
  const effectiveGlintOp = pose.glintOp * glintFade * Math.min(1, pose.pillOp);
  const glowRx = Math.max(5, pose.pillW * 0.5 + 2.2);
  const glowRy = pose.pillOp < 0.2 ? 5.5 : Math.max(4.5, pose.pillH * 0.5 + 2.2);
  const effectiveGlowOp = pose.pillOp < 0.2 ? 0 : pose.glowOp;
  const dStr = `M 8 22 Q 22 ${(22 + pose.arcBend).toFixed(2)} 36 22`;

  const applySide = (
    glow: SVGEllipseElement | null,
    pill: SVGRectElement | null,
    glint: SVGEllipseElement | null,
    arc: SVGPathElement | null
  ) => {
    if (glow) {
      glow.setAttribute("rx", glowRx.toFixed(2));
      glow.setAttribute("ry", glowRy.toFixed(2));
      glow.setAttribute("opacity", effectiveGlowOp.toFixed(2));
      glow.setAttribute("fill", "#38bdf8");
    }
    if (pill) {
      pill.setAttribute("x", px.toFixed(2));
      pill.setAttribute("y", py.toFixed(2));
      pill.setAttribute("width", pose.pillW.toFixed(2));
      pill.setAttribute("height", Math.max(2, pose.pillH).toFixed(2));
      pill.setAttribute("rx", Math.max(1, prx).toFixed(2));
      pill.setAttribute("fill", pillFill);
      pill.setAttribute("opacity", pose.pillOp.toFixed(2));
    }
    if (glint) {
      glint.setAttribute("cy", glintCy.toFixed(2));
      glint.setAttribute("ry", glintRy.toFixed(2));
      glint.setAttribute("opacity", effectiveGlintOp.toFixed(2));
    }
    if (arc) {
      arc.setAttribute("d", dStr);
      arc.setAttribute("stroke", arcStroke);
      arc.setAttribute("opacity", pose.arcOp.toFixed(2));
    }
  };

  applySide(
    refs.leftEyeGlowRef.current,
    refs.leftEyePillRef.current,
    refs.leftEyeGlintRef.current,
    refs.leftEyeArcRef.current
  );
  applySide(
    refs.rightEyeGlowRef.current,
    refs.rightEyePillRef.current,
    refs.rightEyeGlintRef.current,
    refs.rightEyeArcRef.current
  );
}

/** Positions or hides the floating music note and equalizer bars for the active layout state. */
export function syncMusicOverlayLayout(
  refs: MotionDomRefs,
  music: BuddyMusicRuntime,
  state: BuddyState,
  dockEdge: DockEdge
): void {
  const showMusic =
    music.playing && (state === "music" || state === "peek" || state === "expanded");
  const noteEl = refs.musicNoteRef.current;
  const eqEl = refs.musicEqRef.current;
  if (!noteEl || !eqEl) return;

  if (!showMusic) {
    noteEl.classList.add("hidden");
    eqEl.classList.add("hidden");
    return;
  }

  noteEl.classList.remove("hidden");
  eqEl.classList.remove("hidden");
  const side = isSideDock(dockEdge);

  if (state === "expanded") {
    noteEl.style.left = side ? "calc(50% - 92px)" : "calc(50% - 110px)";
    noteEl.style.top = "50%";
    noteEl.style.right = "auto";
    noteEl.style.fontSize = side ? "19px" : "22px";
    eqEl.style.left = side ? "calc(50% + 68px)" : "calc(50% + 84px)";
    eqEl.style.right = "auto";
    eqEl.style.top = "50%";
    eqEl.style.gap = side ? "3px" : "4px";
    eqEl.style.height = side ? "26px" : "32px";
  } else {
    noteEl.style.left = "calc(50% - 76px)";
    noteEl.style.top = "50%";
    noteEl.style.right = "auto";
    noteEl.style.fontSize = "15px";
    eqEl.style.left = "calc(50% + 52px)";
    eqEl.style.right = "auto";
    eqEl.style.top = "50%";
    eqEl.style.gap = "3px";
    eqEl.style.height = "22px";
  }
}

/** Steps the 4-bar equalizer and floating musical note, returning the current beat punch scalar. */
export function stepMusicOverlayFrame(
  refs: MotionDomRefs,
  m: BuddyMusicRuntime,
  dt: number,
  isExpandedCtx: boolean
): number {
  m.beatImpulse = Math.max(0, m.beatImpulse - dt * 5.2);
  m.phase += dt * (m.style === "lofi" ? 2.1 : m.style === "edm" ? 4.4 : 3.1);

  const barCap = isExpandedCtx ? 28 : 20;
  const targets = [
    (isExpandedCtx ? 6 : 4) +
      (m.bass * 0.85 + Math.abs(Math.sin(m.phase)) * 0.15) * (isExpandedCtx ? 20 : 15),
    (isExpandedCtx ? 6 : 4) + (m.mid * 0.8 + m.bass * 0.2) * (isExpandedCtx ? 24 : 17),
    (isExpandedCtx ? 6 : 4) +
      (m.mid * 0.65 + m.high * 0.35 + Math.abs(Math.cos(m.phase * 1.3)) * 0.12) *
        (isExpandedCtx ? 22 : 16),
    (isExpandedCtx ? 6 : 4) +
      (m.high * 0.85 + Math.abs(Math.sin(m.phase * 1.7)) * 0.15) * (isExpandedCtx ? 18 : 13),
  ];
  const barAlpha = Math.min(1, dt * 16);
  refs.eqBarRefs.current.forEach((bar, i) => {
    if (!bar) return;
    const prevH = m.eqHeights[i] ?? 4;
    const nextH = prevH + (Math.min(barCap, targets[i] ?? 4) - prevH) * barAlpha;
    m.eqHeights[i] = nextH;
    bar.style.height = `${nextH.toFixed(1)}px`;
    bar.style.width = isExpandedCtx ? "3.5px" : "3px";
  });

  const noteEl = refs.musicNoteRef.current;
  if (noteEl) {
    const noteLift =
      Math.sin(m.phase * 0.9) * (isExpandedCtx ? 3.2 : 1.8) -
      m.beatImpulse * (isExpandedCtx ? 2.6 : 1.5);
    const noteTilt = Math.sin(m.phase * 0.9) * (isExpandedCtx ? 7.0 : 4.5);
    noteEl.style.transform = `translateY(calc(-50% + ${noteLift.toFixed(1)}px)) rotate(${noteTilt.toFixed(1)}deg)`;
    noteEl.style.opacity = (0.76 + Math.sin(m.phase) * 0.2).toFixed(2);
  }

  return Math.max(m.beatImpulse, m.bass * 0.72);
}

/** Applies the current spring dimensions and dock edge to the SVG pill, clip-path, and eye stage. */
export function applyPillLayoutGeometry(
  refs: MotionDomRefs,
  s: SpringState,
  dims: LayoutDims,
  dock: DockEdge
): void {
  const side = isSideDock(dock);
  const clampedW = Math.min(dims.canvas_w - dims.pad * 2, Math.max(36, s.w));
  const clampedH = Math.min(dims.canvas_h - dims.pad * 2, Math.max(36, s.h));

  let boxX = (dims.canvas_w - clampedW) / 2;
  let boxY = dims.pad;
  if (dock === "left") {
    boxX = dims.pad;
    boxY = (dims.canvas_h - clampedH) / 2;
  } else if (dock === "right") {
    boxX = dims.canvas_w - dims.pad - clampedW;
    boxY = (dims.canvas_h - clampedH) / 2;
  } else if (dock === "bottom") {
    boxX = (dims.canvas_w - clampedW) / 2;
    boxY = dims.canvas_h - dims.pad - clampedH;
  }

  const rad = Math.min(s.r, clampedW / 2, clampedH / 2);

  if (refs.pillRectRef.current && refs.pillShadowRef.current) {
    const wStr = clampedW.toFixed(1);
    const hStr = clampedH.toFixed(1);
    const rStr = rad.toFixed(1);
    const xStr = boxX.toFixed(1);
    const yStr = boxY.toFixed(1);

    refs.pillRectRef.current.setAttribute("x", xStr);
    refs.pillRectRef.current.setAttribute("y", yStr);
    refs.pillRectRef.current.setAttribute("width", wStr);
    refs.pillRectRef.current.setAttribute("height", hStr);
    refs.pillRectRef.current.setAttribute("rx", rStr);

    refs.pillShadowRef.current.setAttribute("x", (boxX - 1.5).toFixed(1));
    refs.pillShadowRef.current.setAttribute("y", (boxY + 1).toFixed(1));
    refs.pillShadowRef.current.setAttribute("width", (clampedW + 3).toFixed(1));
    refs.pillShadowRef.current.setAttribute("height", (clampedH + 3).toFixed(1));
    refs.pillShadowRef.current.setAttribute("rx", (rad + 1.5).toFixed(1));
  }

  if (refs.clipBoxRef.current) {
    const insetTop = Math.max(0, boxY).toFixed(1);
    const insetLeft = Math.max(0, boxX).toFixed(1);
    const insetRight = Math.max(0, dims.canvas_w - boxX - clampedW).toFixed(1);
    const insetBottom = Math.max(0, dims.canvas_h - boxY - clampedH).toFixed(1);
    refs.clipBoxRef.current.style.clipPath = `inset(${insetTop}px ${insetRight}px ${insetBottom}px ${insetLeft}px round ${rad.toFixed(1)}px)`;
  }

  if (refs.morphLayerRef.current) {
    const originX = (boxX + clampedW / 2).toFixed(1);
    const originY = (boxY + clampedH / 2).toFixed(1);
    refs.morphLayerRef.current.style.transformOrigin = `${originX}px ${originY}px`;
  }

  if (refs.eyesStageRef.current) {
    if (side) {
      refs.eyesStageRef.current.style.width = `${s.stageW.toFixed(1)}px`;
      refs.eyesStageRef.current.style.height = "100%";
    } else {
      refs.eyesStageRef.current.style.width = "100%";
      refs.eyesStageRef.current.style.height = `${s.stageH.toFixed(1)}px`;
    }
  }
}

/** Applies final spring transforms to the morph layer, head pivot, and eyes pair. */
export function applyFrameTransforms(
  refs: MotionDomRefs,
  s: SpringState,
  st: BuddyState,
  dock: DockEdge
): void {
  const side = isSideDock(dock);
  if (refs.morphLayerRef.current) {
    if (st === "expanded") {
      refs.morphLayerRef.current.style.transform = "";
    } else {
      const safeRot = Math.max(-3.5, Math.min(3.5, s.capRot));
      const safeScale = Math.max(0.92, Math.min(1.045, s.capScale));
      // Slight inward cushion away from the screen edge when tilting or scaling so the pill never clips off-screen
      const extraLift = Math.abs(safeRot) * 0.55 + Math.max(0, safeScale - 1) * 24;
      let tx = 0;
      let ty = s.capY;
      if (dock === "top") ty += extraLift;
      else if (dock === "bottom") ty -= extraLift;
      else if (dock === "left") tx += extraLift;
      else if (dock === "right") tx -= extraLift;
      refs.morphLayerRef.current.style.transform = `translate3d(${tx.toFixed(2)}px, ${ty.toFixed(2)}px, 0) rotate(${safeRot.toFixed(2)}deg) scale(${safeScale.toFixed(4)})`;
    }
  }

  if (refs.facePivotRef.current) {
    if (side) {
      refs.facePivotRef.current.style.width = "220px";
      refs.facePivotRef.current.style.height = "64px";
      refs.facePivotRef.current.style.position = "absolute";
      refs.facePivotRef.current.style.left = "50%";
      refs.facePivotRef.current.style.top = "50%";
      refs.facePivotRef.current.style.transform = `translate(-50%, -50%) rotate(${s.headRot.toFixed(2)}deg)`;
    } else {
      refs.facePivotRef.current.style.width = "100%";
      refs.facePivotRef.current.style.height = "100%";
      refs.facePivotRef.current.style.position = "relative";
      refs.facePivotRef.current.style.left = "0";
      refs.facePivotRef.current.style.top = "0";
      refs.facePivotRef.current.style.transform = `rotate(${s.headRot.toFixed(2)}deg)`;
    }
  }

  if (refs.eyesPairRef.current) {
    const eyeScale = s.eyeSize / 44.0;
    refs.eyesPairRef.current.style.transform = `translate(${s.ex.toFixed(2)}px, ${s.ey.toFixed(2)}px) rotate(${s.eRot.toFixed(2)}deg) scale(${(eyeScale * s.esx).toFixed(3)}, ${(eyeScale * s.esy).toFixed(3)})`;
  }
}
