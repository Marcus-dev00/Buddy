import { lazy, Suspense, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Bell,
  Clock,
  Download,
  Loader2,
  MessageSquare,
  Settings,
} from "lucide-react";
import { BuddyPillFace } from "./components/BuddyPillFace";
import ChatTab, { memoryToAttachment } from "./components/ChatTab";
import { FloatingBubbleOverlay } from "./components/FloatingBubbleOverlay";
import { ToastBar } from "./components/ToastBar";
import { WhatsNewModal } from "./components/WhatsNewModal";
import { WindowModeShell } from "./components/WindowModeShell";
import { WindowMorphOverlay } from "./components/WindowMorphOverlay";
import { useAppUpdates } from "./hooks/useAppUpdates";
import { useBuddyEvents } from "./hooks/useBuddyEvents";
import { isSideDock, useBuddyMotion } from "./hooks/useBuddyMotion";
import { makeWelcomeMessage, useChatSession } from "./hooks/useChatSession";
import { useFloatingBubbles } from "./hooks/useFloatingBubbles";
import { useThinkingCapability } from "./hooks/useThinkingCapability";
import { useWindowAndDock } from "./hooks/useWindowAndDock";
import { getStrings } from "./i18n";
import {
  clampThinkingLevel,
  normalizeThinkingLevel,
  resolveActiveChatModel,
} from "./thinking";
import { logUiError, onUiError } from "./utils/log";
import type {
  AgentPermissionMode,
  AppSettings,
  BrowserPreviewPayload,
  BrowserStatePayload,
  BuddyState,
  DockEdge,
  LayoutDims,
  MusicStyle,
  PluginListResponse,
  PluginProgressPayload,
  ShareStatePayload,
  SkillInfo,
  TabId,
  ThinkingLevel,
  TimerTickPayload,
  UiLang,
} from "./types";

const MemoryTab = lazy(() => import("./components/MemoryTab"));
const SettingsTab = lazy(() => import("./components/SettingsTab"));

const DEFAULT_SETTINGS: AppSettings = {
  api_provider: "openai",
  base_url: "https://api.xiaomimimo.com/v1",
  model_id: "mimo-v2-flash",
  persona_id: "warm_companion",
  auto_hide_stealth: false,
  music_reactive: true,
  launch_at_startup: false,
  has_api_key: false,
  agent_mode: true,
  thinking_level: "medium",
  agent_workspace: "",
  ui_language: "en",
  auto_collapse_on_blur: false,
  agent_permission_mode: "default",
};

const DEFAULT_LAYOUT_DIMS: LayoutDims = {
  v_w: 420,
  v_h: 460,
  h_w: 456,
  h_h: 460,
  canvas_w: 472,
  canvas_h: 476,
  pad: 8,
};

function computeCardPosStyle(dockEdge: DockEdge, dims: LayoutDims): React.CSSProperties {
  if (dockEdge === "left") {
    return {
      left: dims.pad,
      top: (dims.canvas_h - dims.h_h) / 2,
      width: dims.h_w,
      height: dims.h_h,
      flexDirection: "row",
    };
  }
  if (dockEdge === "right") {
    return {
      left: dims.canvas_w - dims.pad - dims.h_w,
      top: (dims.canvas_h - dims.h_h) / 2,
      width: dims.h_w,
      height: dims.h_h,
      flexDirection: "row-reverse",
    };
  }
  if (dockEdge === "bottom") {
    return {
      left: (dims.canvas_w - dims.v_w) / 2,
      top: dims.canvas_h - dims.pad - dims.v_h,
      width: dims.v_w,
      height: dims.v_h,
      flexDirection: "column-reverse",
    };
  }
  return {
    left: (dims.canvas_w - dims.v_w) / 2,
    top: dims.pad,
    width: dims.v_w,
    height: dims.v_h,
    flexDirection: "column",
  };
}

export default function App() {
  const [buddyState, setBuddyState] = useState<BuddyState>("idle");
  const [activeTab, setActiveTab] = useState<TabId>("chat");
  const [heroCurious, setHeroCurious] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [layoutDims, setLayoutDims] = useState<LayoutDims>(DEFAULT_LAYOUT_DIMS);
  const [dockEdge, setDockEdge] = useState<DockEdge>("top");
  const [snapPreview, setSnapPreview] = useState<DockEdge | null>(null);
  const [pluginsData, setPluginsData] = useState<PluginListResponse>({
    plugins: [],
    mirror_prefix: "",
    total_size_bytes: 0,
  });
  const [pluginProgress, setPluginProgress] = useState<Record<string, PluginProgressPayload>>({});
  const [timerState, setTimerState] = useState<TimerTickPayload | null>(null);
  const [shareState, setShareState] = useState<ShareStatePayload | null>(null);
  const [skills, setSkills] = useState<SkillInfo[]>([]);
  const [refreshHz, setRefreshHz] = useState<number>(60);
  const [memoryRefresh, setMemoryRefresh] = useState(0);
  const [browserState, setBrowserState] = useState<BrowserStatePayload | null>(null);
  const [browserPreview, setBrowserPreview] = useState<BrowserPreviewPayload | null>(null);

  const stateRef = useRef<BuddyState>("idle");
  const shareStateRef = useRef<ShareStatePayload | null>(null);
  const focusedRef = useRef(false);
  const thinkingLevelRef = useRef<ThinkingLevel>("medium");
  const langRef = useRef<UiLang>("en");
  const layoutDimsRef = useRef<LayoutDims>(DEFAULT_LAYOUT_DIMS);
  const dockEdgeRef = useRef<DockEdge>("top");
  const snapPreviewRef = useRef<DockEdge | null>(null);
  const isDraggingRef = useRef(false);
  const activeTabRef = useRef<TabId>("chat");
  const peekTargetRef = useRef({ dx: 0, dy: 0 });
  const captureTimerRef = useRef<number | null>(null);
  const cardFrameRef = useRef<HTMLDivElement | null>(null);
  const applyVisualTargetsRef = useRef<(next: BuddyState, thinkingOverride?: boolean) => void>(
    () => {}
  );
  const musicRef = useRef<{
    playing: boolean;
    style: MusicStyle;
    bass: number;
    mid: number;
    high: number;
    beatImpulse: number;
    renderedStyle: MusicStyle;
    eqHeights: number[];
    phase: number;
  }>({
    playing: false,
    style: "lofi",
    bass: 0,
    mid: 0,
    high: 0,
    beatImpulse: 0,
    renderedStyle: "lofi",
    eqHeights: [4, 6, 8, 5],
    phase: 0,
  });

  const switchTab = (tab: TabId) => {
    activeTabRef.current = tab;
    setActiveTab(tab);
    try {
      localStorage.setItem("buddy_active_tab", tab);
    } catch (err) {
      logUiError("localStorage.setItem", err);
    }
  };

  const chat = useChatSession({
    settings,
    browserState,
    switchTab,
    applyVisualTargetsRef,
  });

  const motion = useBuddyMotion({
    setBuddyState,
    stateRef,
    dockEdge,
    dockEdgeRef,
    layoutDims,
    setLayoutDims,
    layoutDimsRef,
    thinkingRef: chat.thinkingRef,
    thinkingLevelRef,
    focusedRef,
    activeTabRef,
    isDraggingRef,
    snapPreviewRef,
    peekTargetRef,
    shareStateRef,
    musicRef,
    captureTimerRef,
    typewriterRef: chat.typewriterRef,
    activeStreamIdRef: chat.activeStreamIdRef,
    switchTab,
    setRefreshHz,
    onTypewriterFlush: (streamId, visibleText) => {
      chat.setMessages((prev) =>
        prev.map((m) => (m.id.toString() === streamId ? { ...m, text: visibleText } : m))
      );
    },
    onTypewriterComplete: () => {
      chat.setIsThinking(false);
      chat.setActiveStreamId(null);
    },
  });
  applyVisualTargetsRef.current = motion.applyVisualTargets;

  const bubbles = useFloatingBubbles({
    buddyState,
    stateRef,
    dockEdge,
    layoutDims,
    shareState,
    uiLanguage: settings.ui_language,
    activeConversationIdRef: chat.activeConversationIdRef,
    setActiveConversationId: chat.setActiveConversationId,
    setMessages: chat.setMessages,
    switchTab,
    transitionTo: motion.transitionTo,
  });

  const windowDock = useWindowAndDock({
    buddyState,
    stateRef,
    dockEdgeRef,
    setDockEdge,
    snapPreviewRef,
    setSnapPreview,
    isDraggingRef,
    pillRectRef: motion.refs.pillRectRef,
    applyVisualTargets: motion.applyVisualTargets,
    snapSpringsToTargets: motion.snapSpringsToTargets,
    transitionTo: motion.transitionTo,
    restStateOrMusic: motion.restStateOrMusic,
  });

  const updates = useAppUpdates({
    buddyState,
    conversations: chat.conversations,
    hasApiKey: Boolean(settings.has_api_key),
  });

  useBuddyEvents({
    stateRef,
    dockEdgeRef,
    snapPreviewRef,
    layoutDimsRef,
    activeTabRef,
    peekTargetRef,
    musicRef,
    recentTimerRef: chat.recentTimerRef,
    activeStreamIdRef: chat.activeStreamIdRef,
    typewriterRef: chat.typewriterRef,
    thinkingRef: chat.thinkingRef,
    langRef,
    shareStateRef,
    activeConversationIdRef: chat.activeConversationIdRef,
    floatingBubbleRef: bubbles.floatingBubbleRef,
    springRef: motion.springRef,
    setLayoutDims,
    setDockEdge,
    setSnapPreview,
    setAppVersion: updates.setAppVersion,
    setPluginsData,
    setSkills,
    setShareState,
    setBrowserState,
    setBrowserPreview,
    setSettings,
    setMemoryRefresh,
    setRecentMemory: chat.setRecentMemory,
    setAttachments: chat.setAttachments,
    setActiveTab,
    setMessages: chat.setMessages,
    setIsThinking: chat.setIsThinking,
    setActiveStreamId: chat.setActiveStreamId,
    setAvailableUpdate: updates.setAvailableUpdate,
    setUpdateProgress: updates.setUpdateProgress,
    setPluginProgress,
    setTimerState,
    loadConversationMessages: chat.loadConversationMessages,
    refreshConversations: chat.refreshConversations,
    applyVisualTargets: motion.applyVisualTargets,
    transitionTo: motion.transitionTo,
    restStateOrMusic: motion.restStateOrMusic,
    triggerCapture: motion.triggerCapture,
    renderEyeSvg: motion.renderEyeSvg,
    presentBubble: bubbles.presentBubble,
    dismissBubbleAnimated: bubbles.dismissBubbleAnimated,
  });

  const handleToggleAgentMode = () => {
    if (chat.isThinking) return;
    const next = { ...settings, agent_mode: !settings.agent_mode };
    setSettings(next);
    void invoke<AppSettings>("save_settings", {
      settings: next,
      newApiKey: null,
    })
      .then(setSettings)
      .catch(onUiError("save_settings"));
  };

  const handleChangePermissionMode = (mode: AgentPermissionMode) => {
    setSettings((prev) => ({ ...prev, agent_permission_mode: mode }));
    void invoke<string>("set_agent_permission_mode", { mode })
      .then((normalized) => {
        setSettings((prev) => ({ ...prev, agent_permission_mode: normalized }));
      })
      .catch(onUiError("set_agent_permission_mode"));
  };

  const handleSettingsSaved = (updated: AppSettings) => {
    setSettings(updated);
    const nextLang: UiLang = updated.ui_language === "zh" ? "zh" : "en";
    chat.setMessages((prev) =>
      prev.length === 1 && prev[0].id === 1 ? [makeWelcomeMessage(nextLang)] : prev
    );
  };

  const isExpanded = buddyState === "expanded";
  const sideDocked = isSideDock(dockEdge);
  const enabledPluginsMap: Record<string, boolean> = {};
  const installedPluginsMap: Record<string, boolean> = {};
  for (const p of pluginsData.plugins) {
    enabledPluginsMap[p.id] = p.enabled;
    installedPluginsMap[p.id] = p.installed;
  }

  const dims = layoutDims;
  const activeDims: [number, number] = sideDocked
    ? [dims.h_w, dims.h_h]
    : [dims.v_w, dims.v_h];
  const cardPosStyle = computeCardPosStyle(dockEdge, dims);

  const lang: UiLang = settings.ui_language === "zh" ? "zh" : "en";
  langRef.current = lang;
  const activeChatModel = resolveActiveChatModel(settings);
  const thinkingCapability = useThinkingCapability(activeChatModel);
  const thinkingLevel: ThinkingLevel = clampThinkingLevel(
    normalizeThinkingLevel(settings.thinking_level),
    thinkingCapability
  );
  thinkingLevelRef.current = thinkingLevel;
  const ui = getStrings(lang);

  const workbenchContent = (
    <>
      <ToastBar />
      {bubbles.dueReminderBanner && (
        <div className="mb-2 rounded-xl bg-amber-500/15 border border-amber-400/35 px-2.5 py-1.5 flex items-center justify-between gap-2 shrink-0">
          <div className="min-w-0 flex items-center gap-1.5 text-[11px] text-amber-100">
            <Bell className="w-3.5 h-3.5 text-amber-300 shrink-0" />
            <span className="truncate font-medium">{bubbles.dueReminderBanner.title}</span>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => {
                const rid = bubbles.dueReminderBanner!.id;
                bubbles.setDueReminderBanner(null);
                void invoke("snooze_reminder", { id: rid, minutes: 5 }).catch(
                  onUiError("snooze_reminder")
                );
              }}
              className="px-2 py-0.5 rounded-lg bg-amber-400/90 hover:bg-amber-300 text-[10px] font-semibold text-slate-950 transition"
            >
              {ui.chat.reminderSnooze}
            </button>
            <button
              type="button"
              onClick={() => bubbles.setDueReminderBanner(null)}
              className="px-2 py-0.5 rounded-lg bg-white/10 hover:bg-white/20 text-[10px] text-white/80 transition"
            >
              {ui.chat.reminderDone}
            </button>
          </div>
        </div>
      )}

      {updates.availableUpdate && (
        <div className="mb-2 rounded-xl bg-white/[0.08] border border-white/15 px-2.5 py-1.5 flex items-center justify-between gap-2 shrink-0">
          <div className="min-w-0 text-[11px] text-white/90 truncate">
            <span className="font-medium">{ui.updateBanner}:</span>{" "}
            <span className="font-mono text-white">v{updates.availableUpdate.version}</span>
          </div>
          <button
            type="button"
            disabled={updates.updateProgress !== null}
            onClick={updates.handleInstallUpdate}
            className="shrink-0 inline-flex items-center gap-1 px-2 py-0.5 rounded-lg bg-white hover:bg-white/90 disabled:opacity-60 text-[10.5px] font-medium text-black transition"
          >
            <Download className="w-3 h-3" />
            <span>
              {updates.updateProgress !== null
                ? `${ui.updatingPct} ${updates.updateProgress}%`
                : ui.updateNow}
            </span>
          </button>
        </div>
      )}

      {activeTab === "chat" && (
        <ChatTab
          lang={lang}
          isWindowMode={windowDock.isWindowMode}
          agentMode={settings.agent_mode}
          permissionMode={
            settings.agent_permission_mode === "ask" ||
            settings.agent_permission_mode === "auto"
              ? settings.agent_permission_mode
              : "default"
          }
          thinkingLevel={thinkingLevel}
          activeStreamId={chat.activeStreamId}
          messages={chat.messages}
          conversations={chat.conversations}
          activeConversationId={chat.activeConversationId}
          chatInput={chat.chatInput}
          onChangeInput={chat.setChatInput}
          onFocusInput={(focused) => {
            focusedRef.current = focused;
          }}
          isThinking={chat.isThinking}
          attachments={chat.attachments}
          recentMemory={chat.recentMemory}
          onDismissRecent={() => chat.setRecentMemory(null)}
          onRemoveAttachment={(idx) =>
            chat.setAttachments((prev) => prev.filter((_, i) => i !== idx))
          }
          onAddAttachment={(att) =>
            chat.setAttachments((prev) => [...prev, att].slice(0, 6))
          }
          onAddAttachments={(atts) =>
            chat.setAttachments((prev) => [...prev, ...atts].slice(0, 6))
          }
          onSend={(p, a) => void chat.handleSendChat(p, a)}
          onRetryMessage={(id) => void chat.handleRetryMessage(id)}
          onEditMessage={(id, text) => void chat.handleEditMessage(id, text)}
          onStopStream={chat.handleStopStream}
          onToggleAgentMode={handleToggleAgentMode}
          onChangePermissionMode={handleChangePermissionMode}
          onResolveApproval={chat.handleResolveApproval}
          onNewChat={() => void chat.handleNewChat()}
          onSelectConversation={chat.handleSelectConversation}
          onDeleteConversation={(id) => void chat.handleDeleteConversation(id)}
          onRenameConversation={(id, title) => void chat.handleRenameConversation(id, title)}
          onOpenSettings={() => switchTab("settings")}
          enabledPlugins={enabledPluginsMap}
          installedPlugins={installedPluginsMap}
          skills={skills}
          onQuickOcr={chat.handleQuickOcr}
          onQuickDownloadUrl={chat.handleQuickDownloadUrl}
          pluginProgress={pluginProgress}
          browserState={browserState}
          browserPreview={browserPreview}
          onHeroCuriousChange={setHeroCurious}
        />
      )}

      {(activeTab === "memory" || activeTab === "settings") && (
        <Suspense
          fallback={
            <div className="flex-1 flex items-center justify-center text-white/45">
              <Loader2 className="w-4 h-4 animate-spin" />
            </div>
          }
        >
          {activeTab === "memory" && (
            <MemoryTab
              lang={lang}
              isWindowMode={windowDock.isWindowMode}
              refreshTrigger={memoryRefresh}
              enabledPlugins={enabledPluginsMap}
              onAskAi={(item) => {
                chat.setAttachments((prev) => [...prev, memoryToAttachment(item)].slice(0, 6));
                switchTab("chat");
              }}
              onOcrExtracted={(ocrText) => {
                chat.setMessages((prev) => [
                  ...prev,
                  {
                    id: Date.now(),
                    role: "assistant",
                    text: `**Offline OCR:**\n\`\`\`\n${ocrText}\n\`\`\``,
                  },
                ]);
                switchTab("chat");
              }}
            />
          )}

          {activeTab === "settings" && (
            <SettingsTab
              isWindowMode={windowDock.isWindowMode}
              settings={settings}
              refreshHz={refreshHz}
              expandedDims={activeDims}
              appVersion={updates.appVersion}
              availableUpdate={updates.availableUpdate}
              updateProgress={updates.updateProgress}
              onSaved={handleSettingsSaved}
              onTriggerSnip={() => {
                windowDock.handleExitWindowMode(true);
                window.setTimeout(() => void invoke("trigger_snip").catch(onUiError("snip")), 180);
              }}
              onTestInhale={() => {
                windowDock.handleExitWindowMode(true);
                window.setTimeout(motion.triggerCapture, 220);
              }}
              onCheckUpdate={updates.handleCheckUpdate}
              onInstallUpdate={updates.handleInstallUpdate}
              onShowWhatsNew={() => updates.setShowWhatsNew(true)}
              onResetDock={windowDock.handleResetDock}
            />
          )}
        </Suspense>
      )}

      {updates.showWhatsNew && (
        <WhatsNewModal
          version={updates.appVersion}
          lang={lang}
          isWindowMode={windowDock.isWindowMode}
          onClose={updates.handleCloseWhatsNew}
        />
      )}
    </>
  );

  const isMorphingWindow = Boolean(windowDock.activeMorph);

  return (
    <div className="w-full h-full bg-transparent relative overflow-hidden pointer-events-none">
      {windowDock.activeMorph && (
        <WindowMorphOverlay
          morph={windowDock.activeMorph}
          onComplete={windowDock.handleMorphComplete}
        />
      )}

      {windowDock.isWindowMode && !isMorphingWindow && (
        <WindowModeShell
          lang={lang}
          activeTab={activeTab}
          isThinking={chat.isThinking}
          isHeroEmpty={
            activeTab === "chat" &&
            !chat.isThinking &&
            chat.attachments.length === 0 &&
            !browserState?.active &&
            chat.messages.every((m) => m.role !== "user")
          }
          heroCurious={heroCurious}
          isWindowMaximized={windowDock.isWindowMaximized}
          windowAnimPhase={windowDock.windowAnimPhase}
          labels={{
            chat: ui.tabs.chat,
            memory: ui.tabs.memory,
            settings: ui.tabs.settings,
            restoreWindowTitle: ui.restoreWindowTitle,
            maximizeWindowTitle: ui.maximizeWindowTitle,
            exitWindowModeTitle: ui.exitWindowModeTitle,
            collapseTitle: ui.collapseTitle,
          }}
          onSwitchTab={switchTab}
          onToggleMaximize={windowDock.handleToggleWindowMaximize}
          onExitWindowMode={windowDock.handleExitWindowMode}
        >
          {workbenchContent}
        </WindowModeShell>
      )}

      {/* DYNAMIC ISLAND CAPSULE & COMPACT PANEL */}
      <div
        ref={motion.refs.morphLayerRef}
        className={`relative pointer-events-none ${
          windowDock.isWindowMode || isMorphingWindow
            ? "hidden"
            : windowDock.windowAnimPhase === "island-in"
            ? "buddy-content-fade"
            : "opacity-100"
        }`}
        style={{
          width: dims.canvas_w,
          height: dims.canvas_h,
          transformOrigin: "center center",
          willChange: isExpanded ? undefined : "transform",
        }}
      >
        <svg
          width={dims.canvas_w}
          height={dims.canvas_h}
          viewBox={`0 0 ${dims.canvas_w} ${dims.canvas_h}`}
          className="absolute top-0 left-0 pointer-events-none overflow-visible"
        >
          <rect ref={motion.refs.pillShadowRef} fill="rgba(0,0,0,0.34)" />
          <rect
            ref={motion.refs.pillRectRef}
            fill="#050507"
            stroke={snapPreview ? "rgba(56,189,248,0.65)" : "rgba(255,255,255,0.14)"}
            strokeWidth={snapPreview ? "1.6" : "1"}
          />
        </svg>

        {snapPreview && (
          <div
            className={`pointer-events-none absolute z-30 rounded-full bg-sky-400/90 shadow-[0_0_14px_rgba(56,189,248,0.85)] transition-opacity ${
              snapPreview === "left"
                ? "left-1 top-1/2 -translate-y-1/2 w-[3px] h-16"
                : snapPreview === "right"
                ? "right-1 top-1/2 -translate-y-1/2 w-[3px] h-16"
                : snapPreview === "bottom"
                ? "bottom-1 left-1/2 -translate-x-1/2 h-[3px] w-20"
                : "top-1 left-1/2 -translate-x-1/2 h-[3px] w-20"
            }`}
          />
        )}

        <div
          ref={motion.refs.clipBoxRef}
          onPointerDown={windowDock.handleDragPointerDown}
          onPointerMove={windowDock.handleDragPointerMove}
          onPointerUp={windowDock.handleDragPointerUp}
          onPointerCancel={windowDock.handleDragPointerUp}
          className={`relative w-full h-full pointer-events-auto ${
            isExpanded ? "cursor-default" : "cursor-grab active:cursor-grabbing"
          }`}
          style={{ willChange: "clip-path" }}
        >
          <div ref={cardFrameRef} className="absolute flex" style={cardPosStyle}>
            {timerState?.active && timerState.total_sec > 0 && (
              <div className="pointer-events-none absolute inset-x-3 bottom-0.5 h-[2.5px] rounded-full bg-white/10 overflow-hidden z-30">
                <div
                  className="h-full bg-gradient-to-r from-sky-400 to-emerald-300 transition-all duration-500"
                  style={{
                    width: `${Math.max(2, Math.round((timerState.remaining_sec / timerState.total_sec) * 100))}%`,
                  }}
                />
              </div>
            )}

            <BuddyPillFace
              eyesStageRef={motion.refs.eyesStageRef}
              facePivotRef={motion.refs.facePivotRef}
              eyesPairRef={motion.refs.eyesPairRef}
              leftEyeShapeRef={motion.refs.leftEyeShapeRef}
              rightEyeShapeRef={motion.refs.rightEyeShapeRef}
              leftEyeGlowRef={motion.refs.leftEyeGlowRef}
              rightEyeGlowRef={motion.refs.rightEyeGlowRef}
              leftEyePillRef={motion.refs.leftEyePillRef}
              rightEyePillRef={motion.refs.rightEyePillRef}
              leftEyeGlintRef={motion.refs.leftEyeGlintRef}
              rightEyeGlintRef={motion.refs.rightEyeGlintRef}
              leftEyeArcRef={motion.refs.leftEyeArcRef}
              rightEyeArcRef={motion.refs.rightEyeArcRef}
              particlesRef={motion.refs.particlesRef}
              particleElsRef={motion.refs.particleElsRef}
              sleepZRef={motion.refs.sleepZRef}
              idleDotsRef={motion.refs.idleDotsRef}
              musicNoteRef={motion.refs.musicNoteRef}
              musicEqRef={motion.refs.musicEqRef}
              eqBarRefs={motion.refs.eqBarRefs}
              isExpanded={isExpanded}
              dockEdge={dockEdge}
              sideDocked={sideDocked}
              buddyState={buddyState}
              shareState={null}
              isMusicPlaying={musicRef.current.playing}
              shareResumeLabel={ui.chat.shareResume}
              sharePauseLabel={ui.chat.sharePause}
              shareStopLabel={ui.chat.shareStop}
              openWindowModeTitle={ui.openWindowModeTitle}
              collapseTitle={ui.collapseTitle}
              onOpenWindowMode={windowDock.handleEnterWindowMode}
              onCollapse={() => motion.transitionTo(motion.restStateOrMusic())}
            />

            <div
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => e.stopPropagation()}
              className={`flex-1 flex flex-col min-w-0 min-h-0 cursor-default transition-opacity duration-150 ${
                sideDocked
                  ? "px-3.5 pt-3 pb-2.5"
                  : dockEdge === "bottom"
                  ? "px-4 pt-3 pb-1.5"
                  : "px-4 pb-2.5"
              } ${
                isExpanded ? "opacity-100 pointer-events-auto" : "opacity-0 pointer-events-none"
              }`}
            >
              {!windowDock.isWindowMode && workbenchContent}

              <div className="mt-2 pt-2 border-t border-white/[0.08] flex items-center justify-center gap-2 shrink-0">
                {(
                  [
                    { id: "chat", label: ui.tabs.chat, Icon: MessageSquare },
                    { id: "memory", label: ui.tabs.memory, Icon: Clock },
                    { id: "settings", label: ui.tabs.settings, Icon: Settings },
                  ] as const
                ).map(({ id, label, Icon }) => {
                  const active = activeTab === id;
                  return (
                    <button
                      key={id}
                      onClick={() => switchTab(id)}
                      title={label}
                      className={`flex items-center gap-1.5 px-2.5 py-1 rounded-full border text-[11px] font-medium transition-all duration-200 ${
                        active
                          ? "bg-white/[0.11] border-white/[0.15] text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.16)]"
                          : "border-transparent text-white/42 hover:text-white/80 hover:bg-white/[0.04]"
                      }`}
                    >
                      <Icon className="w-3.5 h-3.5 shrink-0" />
                      {active && <span>{label}</span>}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        </div>
      </div>

      {bubbles.floatingBubble &&
        (bubbles.floatingBubble.kind !== "share_whisper" || shareState?.active) &&
        !isExpanded &&
        buddyState !== "stealth" && (
          <FloatingBubbleOverlay
            bubble={bubbles.floatingBubble}
            bubbleVisible={bubbles.bubbleVisible}
            dockEdge={dockEdge}
            dims={dims}
            whisperRef={bubbles.whisperRef}
            dismissLabel={
              bubbles.floatingBubble.kind === "reminder"
                ? ui.chat.reminderDone
                : ui.chat.whisperDismiss
            }
            actionLabel={
              bubbles.floatingBubble.kind === "reminder"
                ? ui.chat.reminderSnooze
                : bubbles.floatingBubble.kind === "share_whisper"
                ? ui.chat.whisperReply
                : ui.chat.replyView
            }
            onHoverChange={bubbles.setWhisperHovered}
            onDismiss={bubbles.dismissBubbleAnimated}
            onOpen={() => void bubbles.handleOpenBubble()}
          />
        )}
    </div>
  );
}
