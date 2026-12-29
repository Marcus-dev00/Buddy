import { useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { makeWelcomeGreeting } from "../i18n";
import { logUiError, onUiError } from "../utils/log";
import type {
  AgentStep,
  AppSettings,
  ApprovalDecision,
  AttachmentPayload,
  BrowserStatePayload,
  BuddyState,
  ChatMessage,
  ConversationSummary,
  MemoryItem,
  OcrResult,
  PluginToolOutput,
  TabId,
  UiLang,
} from "../types";

interface StoredChatRow {
  id: number;
  role: "user" | "assistant";
  content: string;
  attachments_json: string | null;
  agent_steps_json: string | null;
  thought_text: string | null;
}

export function makeWelcomeMessage(lang: UiLang): ChatMessage {
  return {
    id: 1,
    role: "assistant",
    text: makeWelcomeGreeting(lang),
  };
}

interface UseChatSessionParams {
  settings: AppSettings;
  browserState: BrowserStatePayload | null;
  switchTab: (tab: TabId) => void;
  applyVisualTargetsRef: React.MutableRefObject<
    (next: BuddyState, thinkingOverride?: boolean) => void
  >;
}

/**
 * Owns all desktop chat conversation state, message streaming / steering / retry / edit,
 * attachments, approvals, and quick OCR / media-download chat actions.
 */
export function useChatSession({
  settings,
  browserState,
  switchTab,
  applyVisualTargetsRef,
}: UseChatSessionParams) {
  const [attachments, setAttachments] = useState<AttachmentPayload[]>([]);
  const [recentMemory, setRecentMemory] = useState<MemoryItem | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>(() => [makeWelcomeMessage("en")]);
  const [conversations, setConversations] = useState<ConversationSummary[]>([]);
  const [activeConversationId, setActiveConversationId] = useState<number | null>(null);
  const [chatInput, setChatInput] = useState("");
  const [isThinking, setIsThinking] = useState(false);
  const [activeStreamId, setActiveStreamId] = useState<string | null>(null);

  const activeConversationIdRef = useRef<number | null>(null);
  const thinkingRef = useRef(false);
  const activeStreamIdRef = useRef<string | null>(null);
  const recentTimerRef = useRef<number | null>(null);
  const typewriterRef = useRef<{
    streamId: string | null;
    chars: string[];
    shownLen: number;
    streamDone: boolean;
    acc: number;
    lastTick: number;
  }>({
    streamId: null,
    chars: [],
    shownLen: 0,
    streamDone: false,
    acc: 0,
    lastTick: 0,
  });

  const loadConversationMessages = async (convId: number, langOverride?: UiLang) => {
    activeConversationIdRef.current = convId;
    setActiveConversationId(convId);
    const curLang: UiLang = langOverride ?? (settings.ui_language === "zh" ? "zh" : "en");
    try {
      const rows = await invoke<StoredChatRow[]>("list_chat_history", {
        conversationId: convId,
      });
      if (rows.length > 0) {
        setMessages(
          rows.map((r) => ({
            id: r.id,
            role: r.role,
            text: r.content,
            thought: r.thought_text ?? undefined,
            attachments: r.attachments_json
              ? (JSON.parse(r.attachments_json) as AttachmentPayload[])
              : undefined,
            steps: r.agent_steps_json
              ? (JSON.parse(r.agent_steps_json) as AgentStep[])
              : undefined,
          }))
        );
      } else {
        setMessages([makeWelcomeMessage(curLang)]);
      }
    } catch (err) {
      logUiError("list_chat_history", err);
      setMessages([makeWelcomeMessage(curLang)]);
    }
  };

  const refreshConversations = async () => {
    try {
      const list = await invoke<ConversationSummary[]>("list_conversations");
      setConversations(list);
    } catch (err) {
      logUiError("list_conversations", err);
    }
  };

  const handleSendChat = async (
    promptOverride?: string,
    attOverride?: AttachmentPayload[],
    isRetry = false
  ) => {
    const rawPrompt = (promptOverride ?? chatInput).trim();
    const usedAtts = attOverride ?? attachments;
    if (!rawPrompt && usedAtts.length === 0) return;

    if (isThinking) {
      if (!rawPrompt) return;
      const cid = activeConversationIdRef.current ?? 1;
      if (!promptOverride && !isRetry) setChatInput("");
      const steerMsgId = Date.now();
      const sid = activeStreamIdRef.current;
      setMessages((prev) => {
        const nextMsg: ChatMessage = { id: steerMsgId, role: "user", text: rawPrompt };
        if (!sid) return [...prev, nextMsg];
        const idx = prev.findIndex((m) => m.id.toString() === sid);
        if (idx === -1) return [...prev, nextMsg];
        const copy = prev.slice();
        copy.splice(idx, 0, nextMsg);
        return copy;
      });
      void invoke("steer_chat_stream", { conversationId: cid, prompt: rawPrompt }).catch(
        onUiError("steer_chat_stream", true)
      );
      return;
    }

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

    const finalPrompt = rawPrompt || "Analyze attached item";
    if (!promptOverride && !isRetry) setChatInput("");
    if (!attOverride && !isRetry) setAttachments([]);

    const userMsgId = Date.now();
    const streamId = (userMsgId + 1).toString();
    activeStreamIdRef.current = streamId;
    typewriterRef.current = {
      streamId,
      chars: [],
      shownLen: 0,
      streamDone: false,
      acc: 0,
      lastTick: performance.now(),
    };
    thinkingRef.current = true;
    setIsThinking(true);
    setActiveStreamId(streamId);
    applyVisualTargetsRef.current("expanded", true);

    setMessages((prev) =>
      isRetry
        ? [...prev, { id: userMsgId + 1, role: "assistant", text: "" }]
        : [
            ...prev,
            { id: userMsgId, role: "user", text: finalPrompt, attachments: usedAtts },
            { id: userMsgId + 1, role: "assistant", text: "" },
          ]
    );

    void invoke("send_chat_message", {
      conversationId: convId,
      streamId,
      prompt: finalPrompt,
      attachments: usedAtts,
      isRetry,
    })
      .then(() => refreshConversations())
      .catch((err) => {
        activeStreamIdRef.current = null;
        typewriterRef.current.streamId = null;
        thinkingRef.current = false;
        setIsThinking(false);
        setActiveStreamId(null);
        applyVisualTargetsRef.current("expanded", false);
        setMessages((prev) =>
          prev.map((m) =>
            m.id.toString() === streamId ? { ...m, text: String(err), isError: true } : m
          )
        );
      });
  };

  const handleRetryMessage = async (assistantMsgId: number) => {
    if (isThinking) return;
    const idx = messages.findIndex((m) => m.id === assistantMsgId);
    if (idx === -1) return;
    let prevUser: ChatMessage | null = null;
    for (let i = idx - 1; i >= 0; i -= 1) {
      if (messages[i].role === "user") {
        prevUser = messages[i];
        break;
      }
    }
    if (!prevUser) return;
    setMessages((prev) => prev.filter((m) => m.id !== assistantMsgId));
    await handleSendChat(prevUser.text, prevUser.attachments ?? [], true);
  };

  const handleEditMessage = async (userMsgId: number, newText: string) => {
    const clean = newText.trim();
    if (isThinking || !clean) return;
    const idx = messages.findIndex((m) => m.id === userMsgId && m.role === "user");
    if (idx === -1) return;
    const origAtts = messages[idx].attachments ?? [];
    const userTurnIndex = messages.slice(0, idx).filter((m) => m.role === "user").length;
    const convId = activeConversationIdRef.current;
    if (convId !== null) {
      try {
        await invoke("truncate_conversation_from_user_turn", {
          conversationId: convId,
          userTurnIndex,
        });
      } catch (err) {
        logUiError("truncate_conversation", err);
      }
    }
    setMessages((prev) => prev.slice(0, idx));
    await handleSendChat(clean, origAtts, false);
  };

  const handleRenameConversation = async (id: number, title: string) => {
    const trimmed = title.trim();
    if (!trimmed) return;
    try {
      const updatedTitle = await invoke<string>("rename_conversation", {
        conversationId: id,
        title: trimmed,
      });
      setConversations((prev) =>
        prev.map((c) => (c.id === id ? { ...c, title: updatedTitle } : c))
      );
      await refreshConversations();
    } catch (err) {
      logUiError("rename_conversation", err, true);
    }
  };

  const handleStopStream = () => {
    void invoke("cancel_chat_stream").catch(onUiError("cancel_chat_stream"));
    activeStreamIdRef.current = null;
    typewriterRef.current.streamId = null;
    thinkingRef.current = false;
    setIsThinking(false);
    setActiveStreamId(null);
    applyVisualTargetsRef.current("expanded", false);
  };

  const handleNewChat = async () => {
    if (isThinking) return;
    if (browserState?.active && !browserState.watching) {
      void invoke("close_builtin_browser").catch(onUiError("close_builtin_browser"));
    }
    const curLang: UiLang = settings.ui_language === "zh" ? "zh" : "en";
    try {
      const created = await invoke<ConversationSummary>("create_conversation");
      activeConversationIdRef.current = created.id;
      setActiveConversationId(created.id);
      setMessages([makeWelcomeMessage(curLang)]);
      await refreshConversations();
    } catch (err) {
      logUiError("create_conversation", err);
      setMessages([makeWelcomeMessage(curLang)]);
    }
  };

  const handleSelectConversation = (convId: number) => {
    if (isThinking) return;
    void loadConversationMessages(convId);
  };

  const handleDeleteConversation = async (convId: number) => {
    try {
      await invoke("delete_conversation", { conversationId: convId });
      if (activeConversationIdRef.current === convId) {
        const nextId = await invoke<number>("ensure_active_conversation");
        await loadConversationMessages(nextId);
      }
      await refreshConversations();
    } catch (err) {
      logUiError("delete_conversation", err, true);
    }
  };

  const handleResolveApproval = (stepId: string, decision: ApprovalDecision) => {
    void invoke("resolve_agent_approval", { stepId, decision }).catch(
      onUiError("resolve_agent_approval", true)
    );
  };

  const handleQuickOcr = (source: string) => {
    void invoke<OcrResult>("plugin_offline_ocr", { source })
      .then((res) => {
        const txt = res.text.trim() || "(no text detected)";
        setMessages((prev) => [
          ...prev,
          {
            id: Date.now(),
            role: "assistant",
            text: `**Offline OCR (${res.language}):**\n\`\`\`\n${txt}\n\`\`\``,
          },
        ]);
        switchTab("chat");
      })
      .catch((err) => {
        setMessages((prev) => [
          ...prev,
          { id: Date.now(), role: "assistant", text: String(err), isError: true },
        ]);
      });
  };

  const handleQuickDownloadUrl = (url: string, format: string) => {
    setChatInput("");
    setMessages((prev) => [
      ...prev,
      { id: Date.now(), role: "user", text: `${url} (${format})` },
    ]);
    void invoke<PluginToolOutput>("plugin_download_media", {
      url,
      format,
      outputDir: null,
    })
      .then((res) => {
        setMessages((prev) => [
          ...prev,
          {
            id: Date.now() + 1,
            role: "assistant",
            text: `**${res.summary}**\n\`${res.outputs[0] ?? ""}\``,
            outputPaths: res.outputs,
          },
        ]);
      })
      .catch((err) => {
        setMessages((prev) => [
          ...prev,
          { id: Date.now() + 1, role: "assistant", text: String(err), isError: true },
        ]);
      });
  };

  return {
    attachments,
    setAttachments,
    recentMemory,
    setRecentMemory,
    messages,
    setMessages,
    conversations,
    activeConversationId,
    setActiveConversationId,
    chatInput,
    setChatInput,
    isThinking,
    setIsThinking,
    activeStreamId,
    setActiveStreamId,
    activeConversationIdRef,
    thinkingRef,
    activeStreamIdRef,
    typewriterRef,
    recentTimerRef,
    loadConversationMessages,
    refreshConversations,
    handleSendChat,
    handleRetryMessage,
    handleEditMessage,
    handleRenameConversation,
    handleStopStream,
    handleNewChat,
    handleSelectConversation,
    handleDeleteConversation,
    handleResolveApproval,
    handleQuickOcr,
    handleQuickDownloadUrl,
  };
}
