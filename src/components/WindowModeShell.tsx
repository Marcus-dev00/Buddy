import type React from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Clock,
  Maximize2,
  MessageSquare,
  Minimize2,
  PanelTopClose,
  Settings,
  X,
} from "lucide-react";
import type { WindowAnimPhase } from "../hooks/useWindowAndDock";
import { onUiError } from "../utils/log";
import type { TabId, UiLang } from "../types";

interface WindowModeShellProps {
  lang: UiLang;
  activeTab: TabId;
  isThinking: boolean;
  isWindowMaximized: boolean;
  windowAnimPhase: WindowAnimPhase;
  labels: {
    chat: string;
    memory: string;
    settings: string;
    restoreWindowTitle: string;
    maximizeWindowTitle: string;
    exitWindowModeTitle: string;
    collapseTitle: string;
  };
  onSwitchTab: (tab: TabId) => void;
  onToggleMaximize: () => void;
  onExitWindowMode: (collapseToPill: boolean) => void;
  children: React.ReactNode;
}

export function WindowModeShell({
  lang,
  activeTab,
  isThinking,
  isWindowMaximized,
  windowAnimPhase,
  labels,
  onSwitchTab,
  onToggleMaximize,
  onExitWindowMode,
  children,
}: WindowModeShellProps) {
  return (
    <div
      className={`fixed inset-0 z-40 pointer-events-auto flex flex-col bg-[#050507] text-white overflow-hidden transition-[opacity,transform,border-radius] duration-200 ease-out ${
        isWindowMaximized ? "rounded-none" : "rounded-2xl border border-white/[0.14] shadow-2xl"
      } ${
        windowAnimPhase === "leaving-pill"
          ? "opacity-0 scale-[0.91] -translate-y-7"
          : windowAnimPhase === "leaving-island"
          ? "opacity-0 scale-[0.94] -translate-y-4"
          : windowAnimPhase === "max-pulse"
          ? "buddy-window-pulse"
          : "buddy-window-enter"
      }`}
    >
      {/* Draggable Window Title Bar */}
      <div
        onMouseDown={(e) => {
          if ((e.target as HTMLElement).closest("button")) return;
          if (e.detail === 2) {
            onToggleMaximize();
          } else {
            void invoke("start_window_mode_drag").catch(onUiError("window_drag"));
          }
        }}
        className="h-12 px-5 border-b border-white/[0.08] bg-black/80 flex items-center justify-between gap-4 shrink-0 select-none cursor-grab active:cursor-grabbing"
      >
        <div className="flex items-center gap-2.5 shrink-0 w-36">
          <div className="flex items-center gap-1.5">
            <span className={`w-[6px] h-[14px] rounded-full bg-white ${isThinking ? "animate-pulse" : ""}`} />
            <span className={`w-[6px] h-[14px] rounded-full bg-white ${isThinking ? "animate-pulse" : ""}`} />
          </div>
          <span className="text-[14px] font-semibold tracking-tight text-white">Buddy</span>
        </div>

        <div className="flex items-center gap-1 rounded-full bg-white/[0.045] border border-white/[0.09] p-1">
          {(
            [
              { id: "chat", label: labels.chat, Icon: MessageSquare },
              { id: "memory", label: labels.memory, Icon: Clock },
              { id: "settings", label: labels.settings, Icon: Settings },
            ] as const
          ).map(({ id, label, Icon }) => {
            const active = activeTab === id;
            return (
              <button
                key={id}
                type="button"
                onClick={() => onSwitchTab(id)}
                className={`flex items-center gap-1.5 px-3.5 py-1 rounded-full text-[12.5px] font-medium transition ${
                  active
                    ? "bg-white text-black"
                    : "text-white/55 hover:text-white hover:bg-white/[0.06]"
                }`}
              >
                <Icon className="w-3.5 h-3.5 shrink-0" />
                <span>{label}</span>
              </button>
            );
          })}
        </div>

        <div className="flex items-center justify-end gap-1.5 shrink-0 w-36">
          <button
            type="button"
            onClick={onToggleMaximize}
            title={isWindowMaximized ? labels.restoreWindowTitle : labels.maximizeWindowTitle}
            className="w-8 h-8 rounded-lg bg-white/[0.06] hover:bg-white/[0.15] text-white/75 hover:text-white flex items-center justify-center transition"
          >
            {isWindowMaximized ? (
              <Minimize2 className="w-3.5 h-3.5" />
            ) : (
              <Maximize2 className="w-3.5 h-3.5" />
            )}
          </button>
          <button
            type="button"
            onClick={() => onExitWindowMode(false)}
            title={labels.exitWindowModeTitle}
            className="px-2.5 h-8 rounded-lg bg-white/[0.06] hover:bg-white/[0.15] text-[11.5px] text-white/80 hover:text-white inline-flex items-center gap-1.5 transition"
          >
            <PanelTopClose className="w-3.5 h-3.5" />
            <span>{lang === "zh" ? "灵动岛" : "Island"}</span>
          </button>
          <button
            type="button"
            onClick={() => onExitWindowMode(true)}
            title={labels.collapseTitle}
            className="w-8 h-8 rounded-lg bg-white/[0.06] hover:bg-rose-500/30 text-white/75 hover:text-white flex items-center justify-center transition"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Spacious Full Window Body */}
      <div className={`flex-1 flex flex-col min-h-0 ${activeTab === "chat" ? "p-0" : "px-6 py-4"}`}>
        {children}
      </div>
    </div>
  );
}
