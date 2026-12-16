import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  DEFAULT_THINKING_CAPABILITY,
  hydrateThinkingCapability,
  normalizeThinkingMode,
  type ModelThinkingCapability,
  type ThinkingCapabilityDto,
} from "../thinking";
import type { ModelProfile } from "../types";

type ThinkingModelInput = Pick<
  ModelProfile,
  "api_provider" | "base_url" | "model_id" | "thinking_mode"
>;

const capabilityCache = new Map<string, ModelThinkingCapability>();

function buildCacheKey(model?: ThinkingModelInput | null): string {
  const provider = (model?.api_provider ?? "openai").trim().toLowerCase();
  const baseUrl = (model?.base_url ?? "").trim().toLowerCase();
  const modelId = (model?.model_id ?? "").trim().toLowerCase();
  const mode = normalizeThinkingMode(model?.thinking_mode);
  return `${provider}|${baseUrl}|${modelId}|${mode}`;
}

/**
 * Resolves model thinking capability from the Rust backend (`get_thinking_capability`),
 * ensuring `src-tauri/src/thinking.rs` is the sole source of truth with zero TS/Rust drift.
 */
export function useThinkingCapability(
  model?: ThinkingModelInput | null
): ModelThinkingCapability {
  const apiProvider = model?.api_provider ?? "openai";
  const baseUrl = model?.base_url ?? "";
  const modelId = model?.model_id ?? "";
  const thinkingMode = normalizeThinkingMode(model?.thinking_mode);
  const cacheKey = buildCacheKey(model);

  const [cap, setCap] = useState<ModelThinkingCapability>(
    () => capabilityCache.get(cacheKey) ?? DEFAULT_THINKING_CAPABILITY
  );

  useEffect(() => {
    const cached = capabilityCache.get(cacheKey);
    if (cached) {
      setCap(cached);
      return;
    }

    let cancelled = false;
    void invoke<ThinkingCapabilityDto>("get_thinking_capability", {
      apiProvider,
      baseUrl,
      modelId,
      thinkingMode,
    })
      .then((dto) => {
        const hydrated = hydrateThinkingCapability(dto);
        capabilityCache.set(cacheKey, hydrated);
        if (!cancelled) {
          setCap(hydrated);
        }
      })
      .catch((err) => {
        console.warn("[Buddy] get_thinking_capability failed:", err);
      });

    return () => {
      cancelled = true;
    };
  }, [apiProvider, baseUrl, modelId, thinkingMode, cacheKey]);

  return capabilityCache.get(cacheKey) ?? cap;
}
