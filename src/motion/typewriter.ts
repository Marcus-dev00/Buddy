import type { BuddyState } from "../types";
import type { TypewriterRuntime } from "./types";

interface DrainTypewriterContext {
  tw: TypewriterRuntime;
  now: number;
  state: BuddyState;
  onFlush: (streamId: string, visibleText: string) => void;
  onComplete: () => void;
  onClearStream: () => void;
  onExpandedFinished: () => void;
}

/** Smoothly drains buffered streaming tokens onto the chat UI at adaptive cps. */
export function drainTypewriterFrame({
  tw,
  now,
  state,
  onFlush,
  onComplete,
  onClearStream,
  onExpandedFinished,
}: DrainTypewriterContext): void {
  if (!tw.streamId || now - tw.lastTick < 34) {
    return;
  }
  const twDt = Math.min(0.1, (now - tw.lastTick) / 1000);
  tw.lastTick = now;
  const backlog = tw.chars.length - tw.shownLen;
  if (backlog > 0) {
    const cps = Math.min(85, 24 + backlog * 0.45);
    tw.acc += cps * twDt;
    const step = Math.min(backlog, Math.floor(tw.acc));
    if (step > 0) {
      tw.acc -= step;
      tw.shownLen += step;
      const visibleText = tw.chars.slice(0, tw.shownLen).join("");
      onFlush(tw.streamId, visibleText);
    }
  } else if (tw.streamDone) {
    tw.streamId = null;
    onClearStream();
    onComplete();
    if (state === "expanded") {
      onExpandedFinished();
    }
  }
}
