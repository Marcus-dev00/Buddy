import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type React from "react";

interface MiniBuddyEyesProps {
  thinking?: boolean;
  size?: "sm" | "md";
}

/**
 * Borderless compact living companion eyes with cursor gaze tracking,
 * organic blinking, and Buddy's unified cyan glow (`#38bdf8`).
 */
export function MiniBuddyEyes({ thinking = false, size = "sm" }: MiniBuddyEyesProps) {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const [gaze, setGaze] = useState({ dx: 0, dy: 0 });
  const [blinking, setBlinking] = useState(false);
  const [hovered, setHovered] = useState(false);

  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      const el = rootRef.current;
      if (!el) return;
      const r = el.getBoundingClientRect();
      const cx = r.left + r.width / 2;
      const cy = r.top + r.height / 2;
      const dx = Math.max(-2.2, Math.min(2.2, (e.clientX - cx) / 90));
      const dy = Math.max(-1.6, Math.min(1.6, (e.clientY - cy) / 90));
      setGaze({ dx, dy });
    };
    window.addEventListener("mousemove", onMove, { passive: true });
    return () => window.removeEventListener("mousemove", onMove);
  }, []);

  useEffect(() => {
    let timer = 0;
    let blinkEnd = 0;
    const schedule = () => {
      const delay = 2800 + Math.random() * 3000;
      timer = window.setTimeout(() => {
        setBlinking(true);
        blinkEnd = window.setTimeout(() => {
          setBlinking(false);
          schedule();
        }, 140);
      }, delay);
    };
    schedule();
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(blinkEnd);
    };
  }, []);

  const eyeW = size === "md" ? 7 : 6;
  const eyeH = size === "md" ? 15 : 13;
  const gap = size === "md" ? "gap-2" : "gap-1.5";
  const scaleY = blinking ? 0.14 : hovered ? 0.72 : 1;

  return (
    <div
      ref={rootRef}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className={`inline-flex items-center justify-center ${gap} px-0.5 py-0.5 select-none`}
      aria-hidden="true"
    >
      {[0, 1].map((idx) => (
        <span
          key={idx}
          className={`block rounded-full bg-white transition-transform duration-100 ${
            thinking
              ? "animate-pulse shadow-[0_0_8px_rgba(56,189,248,0.85)]"
              : "shadow-[0_0_7px_rgba(56,189,248,0.45)]"
          }`}
          style={{
            width: eyeW,
            height: eyeH,
            transform: `translate(${gaze.dx.toFixed(1)}px, ${gaze.dy.toFixed(1)}px) scaleY(${scaleY})`,
          }}
        />
      ))}
    </div>
  );
}

interface SharedWindowBuddyEyesProps {
  shellRef: React.RefObject<HTMLDivElement | null>;
  isHeroEmpty: boolean;
  thinking?: boolean;
  curious?: boolean;
}

interface EyeAnchorPos {
  cx: number;
  cy: number;
  scale: number;
  ready: boolean;
}

const HERO_EYE_W = 52;
const HERO_EYE_H = 106;
const HERO_EYE_GAP = 44;
const HERO_TOTAL_W = HERO_EYE_W * 2 + HERO_EYE_GAP; // 148
const HEADER_SCALE = 0.135; // 52*0.135 = 7.0px, 106*0.135 = 14.3px, gap = 5.9px

/**
 * Single shared pair of borderless Buddy eyes for Window & Fullscreen mode.
 * Morphs seamlessly via GPU `translate3d + scale` between the centered hero stage
 * (`[data-buddy-eyes-slot="hero"]`) and the top-left header (`[data-buddy-eyes-slot="header"]`)
 * whenever the user sends their first message or starts a new chat.
 */
export function SharedWindowBuddyEyes({
  shellRef,
  isHeroEmpty,
  thinking = false,
  curious = false,
}: SharedWindowBuddyEyesProps) {
  const flightElRef = useRef<HTMLDivElement | null>(null);
  const gazeRef = useRef<HTMLDivElement | null>(null);
  const prevHeroRef = useRef<boolean | null>(null);
  const lastPosRef = useRef<EyeAnchorPos | null>(null);
  const activeAnimRef = useRef<Animation | null>(null);
  const isHeroRef = useRef(isHeroEmpty);
  isHeroRef.current = isHeroEmpty;

  const [pos, setPos] = useState<EyeAnchorPos>({
    cx: 0,
    cy: 0,
    scale: isHeroEmpty ? 1 : HEADER_SCALE,
    ready: false,
  });
  const [blinking, setBlinking] = useState(false);
  const [hovered, setHovered] = useState(false);

  const measureSlot = useCallback(
    (heroMode: boolean): EyeAnchorPos | null => {
      const shell = shellRef.current;
      if (!shell) return null;
      const selector = heroMode
        ? '[data-buddy-eyes-slot="hero"]'
        : '[data-buddy-eyes-slot="header"]';
      const target = shell.querySelector<HTMLElement>(selector);
      if (!target) return null;
      const sr = shell.getBoundingClientRect();
      const tr = target.getBoundingClientRect();
      if (tr.width <= 0 && tr.height <= 0) return null;
      return {
        cx: tr.left - sr.left + tr.width / 2,
        cy: tr.top - sr.top + tr.height / 2,
        scale: heroMode ? 1 : HEADER_SCALE,
        ready: true,
      };
    },
    [shellRef]
  );

  // Measure target slot on mount & trigger deterministic WAAPI flight when switching hero <-> header
  useLayoutEffect(() => {
    const modeChanged = prevHeroRef.current !== null && prevHeroRef.current !== isHeroEmpty;
    prevHeroRef.current = isHeroEmpty;

    const fromPos = lastPosRef.current;
    const next = measureSlot(isHeroEmpty);
    if (next) {
      lastPosRef.current = next;
      setPos(next);

      if (modeChanged && fromPos?.ready && flightElRef.current) {
        activeAnimRef.current?.cancel();
        const midX = (fromPos.cx + next.cx) * 0.5;
        const midY = Math.min(fromPos.cy, next.cy) * 0.65 + Math.max(fromPos.cy, next.cy) * 0.35 - 14;
        const midScale = fromPos.scale + (next.scale - fromPos.scale) * 0.55;
        activeAnimRef.current = flightElRef.current.animate(
          [
            {
              transform: `translate3d(${fromPos.cx.toFixed(2)}px, ${fromPos.cy.toFixed(2)}px, 0) scale(${fromPos.scale})`,
            },
            {
              offset: 0.45,
              transform: `translate3d(${midX.toFixed(2)}px, ${midY.toFixed(2)}px, 0) scale(${midScale.toFixed(4)})`,
            },
            {
              transform: `translate3d(${next.cx.toFixed(2)}px, ${next.cy.toFixed(2)}px, 0) scale(${next.scale})`,
            },
          ],
          {
            duration: 540,
            easing: "cubic-bezier(0.22, 1, 0.36, 1)",
          }
        );
      }
    }

    const raf = window.requestAnimationFrame(() => {
      if (!modeChanged) {
        const settled = measureSlot(isHeroEmpty);
        if (settled) {
          lastPosRef.current = settled;
          setPos(settled);
        }
      }
    });
    return () => {
      window.cancelAnimationFrame(raf);
    };
  }, [isHeroEmpty, measureSlot]);

  useEffect(() => {
    return () => {
      activeAnimRef.current?.cancel();
    };
  }, []);

  // Keep locked to slot on window resize / maximize without lag
  useEffect(() => {
    const shell = shellRef.current;
    if (!shell) return;
    const syncInstant = () => {
      const next = measureSlot(isHeroRef.current);
      if (next) {
        lastPosRef.current = next;
        setPos(next);
      }
    };
    const ro = new ResizeObserver(syncInstant);
    ro.observe(shell);
    const slotEl = shell.querySelector<HTMLElement>(
      isHeroEmpty ? '[data-buddy-eyes-slot="hero"]' : '[data-buddy-eyes-slot="header"]'
    );
    if (slotEl) ro.observe(slotEl);
    window.addEventListener("resize", syncInstant);
    return () => {
      ro.disconnect();
      window.removeEventListener("resize", syncInstant);
    };
  }, [shellRef, isHeroEmpty, measureSlot]);

  // 60fps RAF-smoothed pointer gaze tracking + hover detection without blocking clicks
  useEffect(() => {
    let targetX = 0;
    let targetY = 0;
    let curX = 0;
    let curY = 0;
    let rafId = 0;

    const onPointerMove = (e: PointerEvent) => {
      const el = gazeRef.current;
      if (!el) return;
      const r = el.getBoundingClientRect();
      const cx = r.left + r.width / 2;
      const cy = r.top + r.height / 2;
      const normX = (e.clientX - cx) / Math.max(window.innerWidth * 0.42, 220);
      const normY = (e.clientY - cy) / Math.max(window.innerHeight * 0.42, 200);
      const ampX = isHeroRef.current ? 18 : 16;
      const ampY = isHeroRef.current ? 12 : 11;
      targetX = Math.max(-1, Math.min(1, normX)) * ampX;
      targetY = Math.max(-1, Math.min(1, normY)) * ampY;

      const pad = isHeroRef.current ? 18 : 8;
      const inside =
        e.clientX >= r.left - pad &&
        e.clientX <= r.right + pad &&
        e.clientY >= r.top - pad &&
        e.clientY <= r.bottom + pad;
      setHovered((prev) => (prev === inside ? prev : inside));
    };

    const onPointerLeave = () => {
      targetX = 0;
      targetY = 0;
      setHovered(false);
    };

    const tick = () => {
      curX += (targetX - curX) * 0.14;
      curY += (targetY - curY) * 0.14;
      if (gazeRef.current) {
        gazeRef.current.style.transform = `translate3d(${curX.toFixed(2)}px, ${curY.toFixed(2)}px, 0)`;
      }
      rafId = window.requestAnimationFrame(tick);
    };

    window.addEventListener("pointermove", onPointerMove, { passive: true });
    window.addEventListener("pointerleave", onPointerLeave);
    rafId = window.requestAnimationFrame(tick);

    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerleave", onPointerLeave);
      window.cancelAnimationFrame(rafId);
    };
  }, []);

  // Organic single & double blinks
  useEffect(() => {
    let t1 = 0;
    let t2 = 0;
    let t3 = 0;
    let t4 = 0;
    const schedule = () => {
      const delay = 2500 + Math.random() * 3600;
      t1 = window.setTimeout(() => {
        setBlinking(true);
        t2 = window.setTimeout(() => {
          setBlinking(false);
          if (Math.random() < 0.24) {
            t3 = window.setTimeout(() => {
              setBlinking(true);
              t4 = window.setTimeout(() => {
                setBlinking(false);
                schedule();
              }, 120);
            }, 135);
          } else {
            schedule();
          }
        }, 135);
      }, delay);
    };
    schedule();
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
      window.clearTimeout(t3);
      window.clearTimeout(t4);
    };
  }, []);

  if (!pos.ready) return null;

  const lit = curious || hovered || thinking;

  return (
    <div
      className="pointer-events-none absolute inset-0 z-20 overflow-hidden select-none"
      aria-hidden="true"
    >
      <div
        ref={flightElRef}
        className="absolute top-0 left-0 will-change-transform"
        style={{
          width: HERO_TOTAL_W,
          height: HERO_EYE_H,
          marginLeft: -HERO_TOTAL_W / 2,
          marginTop: -HERO_EYE_H / 2,
          transformOrigin: "center center",
          transform: `translate3d(${pos.cx.toFixed(2)}px, ${pos.cy.toFixed(2)}px, 0) scale(${pos.scale})`,
        }}
      >
        {/* Radial cyan ambient aura: blooms in hero center */}
        <div
          className="pointer-events-none absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 w-72 h-44 rounded-full blur-3xl transition-opacity duration-200"
          style={{
            opacity: isHeroEmpty ? (lit ? 0.92 : 0.62) : 0,
            background:
              "radial-gradient(ellipse at center, rgba(56,189,248,0.28) 0%, rgba(56,189,248,0.08) 48%, rgba(0,0,0,0) 76%)",
          }}
        />

        <div
          ref={gazeRef}
          className="relative flex items-center justify-center will-change-transform"
          style={{ gap: HERO_EYE_GAP }}
        >
          {[0, 1].map((idx) => (
            <div
              key={idx}
              className={`relative rounded-full bg-white transition-[transform,box-shadow] duration-150 ease-out ${
                thinking && !isHeroEmpty ? "animate-pulse" : ""
              }`}
              style={{
                width: HERO_EYE_W,
                height: HERO_EYE_H,
                transform: blinking
                  ? "scaleY(0.06) scaleX(1.1)"
                  : hovered
                  ? "scaleY(0.86) scaleX(1.04)"
                  : "scale(1)",
                boxShadow: lit
                  ? "0 0 28px rgba(255,255,255,0.45), 0 0 74px rgba(56,189,248,0.52)"
                  : "0 0 22px rgba(255,255,255,0.24), 0 0 56px rgba(56,189,248,0.3)",
              }}
            >
              {/* Soft top-left specular highlight */}
              <span
                className="pointer-events-none absolute top-[14%] left-[22%] w-[22%] h-[22%] rounded-full blur-[1.5px] opacity-60"
                style={{ background: "rgba(224,242,254,0.85)" }}
              />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
