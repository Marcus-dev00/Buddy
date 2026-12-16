import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { FloatingBubble } from "../components/FloatingBubbleOverlay";
import { getStrings } from "../i18n";
import { logUiError, onUiError } from "../utils/log";
import type {
  BuddyState,
  ChatMessage,
  DockEdge,
  LayoutDims,
  ReminderDuePayload,
  ShareStatePayload,
  TabId,
  UiLang,
} from "../types";

interface UseFloatingBubblesParams {
  buddyState: BuddyState;
  stateRef: React.MutableRefObject<BuddyState>;
  dockEdge: DockEdge;
  layoutDims: LayoutDims;
  shareState: ShareStatePayload | null;
  uiLanguage: string;
  activeConversationIdRef: React.MutableRefObject<number | null>;
  setActiveConversationId: React.Dispatch<React.SetStateAction<number | null>>;
  setMessages: React.Dispatch<React.SetStateAction<ChatMessage[]>>;
  switchTab: (tab: TabId) => void;
  transitionTo: (next: BuddyState) => void;
}

/**
 * Manages collapsed floating notifications (reply notices, screen-share whispers, due reminders),
 * their native Win32 click-through bounds sync, and due-reminder banners.
 */
export function useFloatingBubbles({
  buddyState,
  stateRef,
  dockEdge,
  layoutDims,
  shareState,
  uiLanguage,
  activeConversationIdRef,
  setActiveConversationId,
  setMessages,
  switchTab,
  transitionTo,
}: UseFloatingBubblesParams) {
  const [floatingBubble, setFloatingBubble] = useState<FloatingBubble | null>(null);
  const [dueReminderBanner, setDueReminderBanner] = useState<ReminderDuePayload | null>(null);
  const [bubbleVisible, setBubbleVisible] = useState(false);
  const [whisperHovered, setWhisperHovered] = useState(false);

  const whisperRef = useRef<HTMLDivElement | null>(null);
  const whisperTimerRef = useRef<number | null>(null);
  const bubbleExitTimerRef = useRef<number | null>(null);
  const floatingBubbleRef = useRef<FloatingBubble | null>(null);

  const presentBubble = (next: FloatingBubble) => {
    if (bubbleExitTimerRef.current) {
      window.clearTimeout(bubbleExitTimerRef.current);
      bubbleExitTimerRef.current = null;
    }
    floatingBubbleRef.current = next;
    setBubbleVisible(false);
    setFloatingBubble(next);
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        setBubbleVisible(true);
      });
    });
  };

  const dismissBubbleAnimated = () => {
    if (whisperTimerRef.current) {
      window.clearTimeout(whisperTimerRef.current);
      whisperTimerRef.current = null;
    }
    setBubbleVisible(false);
    setWhisperHovered(false);
    if (bubbleExitTimerRef.current) {
      window.clearTimeout(bubbleExitTimerRef.current);
    }
    bubbleExitTimerRef.current = window.setTimeout(() => {
      bubbleExitTimerRef.current = null;
      floatingBubbleRef.current = null;
      setFloatingBubble(null);
    }, 220);
  };

  useEffect(() => {
    if (whisperTimerRef.current) {
      window.clearTimeout(whisperTimerRef.current);
      whisperTimerRef.current = null;
    }

    if (buddyState === "expanded" && floatingBubble) {
      if (bubbleExitTimerRef.current) {
        window.clearTimeout(bubbleExitTimerRef.current);
        bubbleExitTimerRef.current = null;
      }
      setBubbleVisible(false);
      floatingBubbleRef.current = null;
      setFloatingBubble(null);
      setWhisperHovered(false);
      void invoke("set_whisper_bounds", { bounds: null }).catch(onUiError("bubbles"));
      return;
    }

    if (!floatingBubble) {
      floatingBubbleRef.current = null;
      setBubbleVisible(false);
      setWhisperHovered(false);
      void invoke("set_whisper_bounds", { bounds: null }).catch(onUiError("bubbles"));
      return;
    }

    const visible =
      buddyState !== "expanded" &&
      buddyState !== "stealth" &&
      (floatingBubble.kind !== "share_whisper" || Boolean(shareState?.active));

    if (visible && whisperRef.current) {
      const el = whisperRef.current;
      const bounds: [number, number, number, number] = [
        el.offsetLeft,
        el.offsetTop,
        el.offsetWidth,
        el.offsetHeight,
      ];
      void invoke("set_whisper_bounds", { bounds }).catch(onUiError("bubbles"));
      if (!whisperHovered) {
        whisperTimerRef.current = window.setTimeout(() => {
          dismissBubbleAnimated();
        }, floatingBubble.durationMs);
      }
    } else {
      void invoke("set_whisper_bounds", { bounds: null }).catch(onUiError("bubbles"));
    }

    return () => {
      if (whisperTimerRef.current) {
        window.clearTimeout(whisperTimerRef.current);
      }
    };
  }, [floatingBubble, shareState?.active, buddyState, dockEdge, layoutDims, whisperHovered]);

  useEffect(() => {
    const curLang: UiLang = uiLanguage === "zh" ? "zh" : "en";
    const unlisten = listen<ReminderDuePayload>("buddy://reminder-due", (event) => {
      const rem = event.payload;
      if (!rem) return;
      if (stateRef.current === "expanded") {
        setDueReminderBanner(rem);
      } else {
        presentBubble({
          kind: "reminder",
          reminderId: rem.id,
          title: rem.title,
          prefix: getStrings(curLang).chat.reminderPrefix,
          durationMs: 28_000,
        });
      }
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [uiLanguage, stateRef]);

  const handleOpenBubble = async () => {
    if (!floatingBubble) return;
    const bubble = floatingBubble;
    if (bubbleExitTimerRef.current) {
      window.clearTimeout(bubbleExitTimerRef.current);
      bubbleExitTimerRef.current = null;
    }
    setBubbleVisible(false);
    floatingBubbleRef.current = null;
    setFloatingBubble(null);
    setWhisperHovered(false);

    if (bubble.kind === "reminder") {
      void invoke("snooze_reminder", { id: bubble.reminderId, minutes: 5 }).catch(
        onUiError("snooze_reminder")
      );
      return;
    }
    if (bubble.kind === "reply_notice") {
      switchTab("chat");
      transitionTo("expanded");
      return;
    }

    const w = bubble.whisper;
    let convId = activeConversationIdRef.current;
    if (convId === null) {
      try {
        convId = await invoke<number>("ensure_active_conversation");
        activeConversationIdRef.current = convId;
        setActiveConversationId(convId);
      } catch (err) {
        logUiError("ensure_active_conversation", err);
        convId = 1;
      }
    }
    try {
      await invoke("accept_share_whisper", { conversationId: convId, text: w.text });
    } catch (err) {
      logUiError("accept_share_whisper", err);
    }
    setMessages((prev) => [...prev, { id: Date.now(), role: "assistant", text: w.text }]);
    transitionTo("expanded");
  };

  return {
    floatingBubble,
    bubbleVisible,
    dueReminderBanner,
    setDueReminderBanner,
    setWhisperHovered,
    whisperRef,
    floatingBubbleRef,
    presentBubble,
    dismissBubbleAnimated,
    handleOpenBubble,
  };
}
