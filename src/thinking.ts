import type {
  AppSettings,
  ModelProfile,
  ThinkingLevel,
  ThinkingModeOverride,
  UiLang,
} from "./types";

export function normalizeThinkingMode(raw?: string): ThinkingModeOverride {
  const s = (raw ?? "").trim().toLowerCase();
  if (s === "native" || s === "prompt") return s;
  return "auto";
}

export interface ThinkingStepCopy {
  short: string;
  label: string;
  descEn: string;
  descZh: string;
}

export type ThinkingStepOverrideKey =
  | "minimal_gemini"
  | "gpt5_minimal"
  | "mimo_binary";

export interface ThinkingCapabilityDto {
  levels: string[];
  is_native: boolean;
  family_name: string;
  step_override?: string | null;
}

export interface ModelThinkingCapability {
  levels: ThinkingLevel[];
  isNative: boolean;
  familyName: string;
  stepOverrides?: Partial<Record<ThinkingLevel, ThinkingStepCopy>>;
}

export const ALL_THINKING_LEVELS: ThinkingLevel[] = [
  "off",
  "low",
  "medium",
  "high",
  "max",
];

export const DEFAULT_THINKING_CAPABILITY: ModelThinkingCapability = {
  levels: ALL_THINKING_LEVELS,
  isNative: false,
  familyName: "Prompt",
};

export function normalizeThinkingLevel(raw: unknown): ThinkingLevel {
  const s = typeof raw === "string" ? raw.trim().toLowerCase() : "";
  if (s === "off" || s === "low" || s === "high" || s === "max") {
    return s;
  }
  return "medium";
}

const MINIMAL_GEMINI_OVERRIDE: Partial<Record<ThinkingLevel, ThinkingStepCopy>> = {
  off: {
    short: "Min",
    label: "Minimal",
    descEn: "Minimal: fewest native thinking tokens (fastest Gemini 3+)",
    descZh: "Minimal：最少原生思考 token（Gemini 3+ 极速模式）",
  },
};

const GPT5_MINIMAL_OVERRIDE: Partial<Record<ThinkingLevel, ThinkingStepCopy>> = {
  off: {
    short: "Min",
    label: "Minimal",
    descEn: "Minimal: lightest native reasoning effort",
    descZh: "Minimal：最轻原生推理开销",
  },
  max: {
    short: "XHigh",
    label: "XHigh",
    descEn: "XHigh: extended maximum reasoning effort",
    descZh: "XHigh：最高原生推理深度",
  },
};

const MIMO_BINARY_OVERRIDE: Partial<Record<ThinkingLevel, ThinkingStepCopy>> = {
  off: {
    short: "Off",
    label: "Off",
    descEn: "Off: disable native thinking for fast direct reply",
    descZh: "Off：关闭原生思考，直接快速回复",
  },
  high: {
    short: "Think",
    label: "Think",
    descEn: "Think: enable native MiMo reasoning mode",
    descZh: "Think：开启 MiMo 原生深度思考",
  },
};

const STEP_OVERRIDE_MAP: Record<
  ThinkingStepOverrideKey,
  Partial<Record<ThinkingLevel, ThinkingStepCopy>>
> = {
  minimal_gemini: MINIMAL_GEMINI_OVERRIDE,
  gpt5_minimal: GPT5_MINIMAL_OVERRIDE,
  mimo_binary: MIMO_BINARY_OVERRIDE,
};

/**
 * Hydrates a capability DTO produced by the single-source-of-truth Rust backend
 * (`src-tauri/src/thinking.rs::describe_thinking_capability`) with localized UI step labels.
 */
export function hydrateThinkingCapability(
  dto?: ThinkingCapabilityDto | null
): ModelThinkingCapability {
  if (!dto) {
    return DEFAULT_THINKING_CAPABILITY;
  }
  const levels = dto.levels
    .map((l) => l.trim().toLowerCase())
    .filter((l): l is ThinkingLevel =>
      ALL_THINKING_LEVELS.includes(l as ThinkingLevel)
    );
  const overrideKey = dto.step_override as ThinkingStepOverrideKey | undefined;
  return {
    levels: levels.length > 0 ? levels : ALL_THINKING_LEVELS,
    isNative: Boolean(dto.is_native),
    familyName: dto.family_name || "Prompt",
    stepOverrides: overrideKey ? STEP_OVERRIDE_MAP[overrideKey] : undefined,
  };
}

function levelRank(lvl: ThinkingLevel): number {
  switch (lvl) {
    case "off":
      return 0;
    case "low":
      return 1;
    case "medium":
      return 2;
    case "high":
      return 3;
    case "max":
      return 4;
  }
}

export function clampThinkingLevel(
  requested: ThinkingLevel,
  cap: ModelThinkingCapability
): ThinkingLevel {
  if (cap.levels.includes(requested)) {
    return requested;
  }
  const reqRank = levelRank(requested);
  const candidates =
    requested !== "off"
      ? cap.levels.filter((l) => l !== "off")
      : cap.levels;
  const pool = candidates.length > 0 ? candidates : cap.levels;
  let best = pool[0] ?? "medium";
  let bestDist = Infinity;
  for (const cand of pool) {
    const r = levelRank(cand);
    const dist = Math.abs(r - reqRank);
    if (dist < bestDist || (dist === bestDist && r < levelRank(best))) {
      best = cand;
      bestDist = dist;
    }
  }
  return best;
}

export function resolveActiveChatModel(
  settings: AppSettings
): Pick<ModelProfile, "api_provider" | "base_url" | "model_id" | "thinking_mode"> {
  const profiles = settings.model_profiles ?? [];
  const chatId = settings.chat_profile_id?.trim() ?? "";
  const match =
    (chatId ? profiles.find((p) => p.id === chatId) : undefined) ?? profiles[0];
  if (match) {
    return match;
  }
  return {
    api_provider: settings.api_provider,
    base_url: settings.base_url,
    model_id: settings.model_id,
  };
}

export function formatThinkingBadge(
  cap: ModelThinkingCapability,
  lang: UiLang
): string {
  if (lang === "zh") {
    return cap.isNative ? `${cap.familyName} · 原生` : `${cap.familyName} · 提示词思考`;
  }
  return cap.isNative ? `${cap.familyName} · Native` : `${cap.familyName} · Prompt`;
}
