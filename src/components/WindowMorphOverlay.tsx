import { useEffect, useLayoutEffect, useRef } from "react";

export type WindowMorphTarget = "window" | "maximized" | "island" | "pill";

export interface MorphBoxRect {
  x: number;
  y: number;
  w: number;
  h: number;
  r: number;
}

export interface WindowMorphPayload {
  from: MorphBoxRect;
  to: MorphBoxRect;
  work_w: number;
  work_h: number;
}

export interface ActiveWindowMorph extends WindowMorphPayload {
  target: WindowMorphTarget;
}

interface WindowMorphOverlayProps {
  morph: ActiveWindowMorph;
  onComplete: () => void;
}

/**
 * Full-work-area transparent spatial morphing stage.
 * Animates Buddy's dark rounded shell + glowing eyes seamlessly from the exact
 * physical starting rect (`from`) to the exact target rect (`to`) across
 * Dynamic Island, Desktop Window, Maximized Fullscreen, and Collapsed Pill modes.
 */
export function WindowMorphOverlay({ morph, onComplete }: WindowMorphOverlayProps) {
  const shellRef = useRef<HTMLDivElement | null>(null);
  const eyesRef = useRef<HTMLDivElement | null>(null);
  const doneRef = useRef(false);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;

  useLayoutEffect(() => {
    doneRef.current = false;
    const shell = shellRef.current;
    const eyes = eyesRef.current;
    if (!shell) return;

    const { from, to, target } = morph;
    const duration = target === "pill" ? 380 : 340;
    const easing = "cubic-bezier(0.22, 1, 0.36, 1)";

    const finishOnce = () => {
      if (doneRef.current) return;
      doneRef.current = true;
      onCompleteRef.current();
    };

    const shellAnim = shell.animate(
      [
        {
          left: `${from.x.toFixed(1)}px`,
          top: `${from.y.toFixed(1)}px`,
          width: `${from.w.toFixed(1)}px`,
          height: `${from.h.toFixed(1)}px`,
          borderRadius: `${from.r.toFixed(1)}px`,
        },
        {
          left: `${to.x.toFixed(1)}px`,
          top: `${to.y.toFixed(1)}px`,
          width: `${to.w.toFixed(1)}px`,
          height: `${to.h.toFixed(1)}px`,
          borderRadius: `${to.r.toFixed(1)}px`,
        },
      ],
      { duration, easing, fill: "forwards" }
    );

    let eyesAnim: Animation | null = null;
    if (eyes) {
      const fromScale = Math.max(0.26, Math.min(1.0, Math.min(from.w / 180, from.h / 140)));
      const toScale =
        target === "pill"
          ? 0.28
          : target === "island"
          ? 0.42
          : Math.max(0.55, Math.min(1.0, Math.min(to.w / 220, to.h / 160)));
      eyesAnim = eyes.animate(
        [
          { transform: `scale(${fromScale.toFixed(3)})`, opacity: 0.92 },
          { transform: `scale(${toScale.toFixed(3)})`, opacity: target === "pill" ? 1 : 0.88 },
        ],
        { duration, easing, fill: "forwards" }
      );
    }

    shellAnim.onfinish = finishOnce;
    const fallbackTimer = window.setTimeout(finishOnce, duration + 70);

    return () => {
      window.clearTimeout(fallbackTimer);
      shellAnim.cancel();
      eyesAnim?.cancel();
    };
  }, [morph]);

  useEffect(() => {
    return () => {
      doneRef.current = true;
    };
  }, []);

  return (
    <div className="fixed inset-0 z-50 pointer-events-none overflow-hidden select-none">
      <div
        ref={shellRef}
        className="fixed bg-[#050507] border border-white/[0.14] shadow-2xl overflow-hidden flex items-center justify-center will-change-[left,top,width,height,border-radius]"
        style={{
          left: morph.from.x,
          top: morph.from.y,
          width: morph.from.w,
          height: morph.from.h,
          borderRadius: morph.from.r,
        }}
      >
        <div
          ref={eyesRef}
          className="flex items-center justify-center gap-11 will-change-transform"
        >
          <span
            className="block w-[46px] h-[94px] rounded-full bg-white"
            style={{
              boxShadow:
                "0 0 22px rgba(255,255,255,0.26), 0 0 56px rgba(56,189,248,0.32)",
            }}
          />
          <span
            className="block w-[46px] h-[94px] rounded-full bg-white"
            style={{
              boxShadow:
                "0 0 22px rgba(255,255,255,0.26), 0 0 56px rgba(56,189,248,0.32)",
            }}
          />
        </div>
      </div>
    </div>
  );
}
