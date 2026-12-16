import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  checkShouldShowWhatsNew,
  markWhatsNewSeen,
} from "../components/WhatsNewModal";
import { logUiError } from "../utils/log";
import type { BuddyState, ConversationSummary, UpdateInfo } from "../types";

interface UseAppUpdatesParams {
  buddyState: BuddyState;
  conversations: ConversationSummary[];
  hasApiKey: boolean;
}

/**
 * Tracks app version, updater availability/download progress, and the one-time
 * post-upgrade "What's New" modal lifecycle.
 */
export function useAppUpdates({
  buddyState,
  conversations,
  hasApiKey,
}: UseAppUpdatesParams) {
  const [appVersion, setAppVersion] = useState<string>("0.1.0");
  const [showWhatsNew, setShowWhatsNew] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<UpdateInfo | null>(null);
  const [updateProgress, setUpdateProgress] = useState<number | null>(null);
  const whatsNewCheckedRef = useRef(false);

  useEffect(() => {
    if (whatsNewCheckedRef.current) return;
    if (buddyState !== "expanded") return;
    if (!appVersion || appVersion === "0.1.0") return;
    whatsNewCheckedRef.current = true;
    const hasPriorUsage =
      conversations.some((c) => c.message_count > 0) ||
      hasApiKey ||
      (() => {
        try {
          return localStorage.getItem("buddy_active_tab") !== null;
        } catch {
          return false;
        }
      })();
    if (checkShouldShowWhatsNew(appVersion, hasPriorUsage)) {
      setShowWhatsNew(true);
    }
  }, [buddyState, appVersion, conversations, hasApiKey]);

  const handleCloseWhatsNew = () => {
    markWhatsNewSeen(appVersion);
    setShowWhatsNew(false);
  };

  const handleCheckUpdate = async (): Promise<{ info: UpdateInfo | null; error?: string }> => {
    try {
      const info = await invoke<UpdateInfo | null>("check_app_update");
      if (info) setAvailableUpdate(info);
      return { info };
    } catch (err) {
      return { info: null, error: String(err) };
    }
  };

  const handleInstallUpdate = () => {
    if (updateProgress !== null) return;
    setUpdateProgress(0);
    void invoke("install_app_update").catch((err) => {
      logUiError("install_app_update", err);
      setUpdateProgress(null);
    });
  };

  return {
    appVersion,
    setAppVersion,
    showWhatsNew,
    setShowWhatsNew,
    availableUpdate,
    setAvailableUpdate,
    updateProgress,
    setUpdateProgress,
    handleCloseWhatsNew,
    handleCheckUpdate,
    handleInstallUpdate,
  };
}
