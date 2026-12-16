import test from "node:test";
import assert from "node:assert/strict";
import {
  ALL_THINKING_LEVELS,
  DEFAULT_THINKING_CAPABILITY,
  clampThinkingLevel,
  formatThinkingBadge,
  hydrateThinkingCapability,
  normalizeThinkingLevel,
  normalizeThinkingMode,
  resolveActiveChatModel,
} from "../src/thinking.ts";

test("normalizeThinkingMode & normalizeThinkingLevel fall back cleanly", () => {
  assert.equal(normalizeThinkingMode("NATIVE"), "native");
  assert.equal(normalizeThinkingMode("Prompt"), "prompt");
  assert.equal(normalizeThinkingMode("unknown"), "auto");

  assert.equal(normalizeThinkingLevel("HIGH"), "high");
  assert.equal(normalizeThinkingLevel("bogus"), "medium");
  assert.equal(normalizeThinkingLevel(null), "medium");
});

test("hydrateThinkingCapability maps backend DTOs and step overrides cleanly", () => {
  const g35 = hydrateThinkingCapability({
    levels: ["off", "low", "medium", "high"],
    is_native: true,
    family_name: "Gemini 3/3.5",
    step_override: "minimal_gemini",
  });
  assert.equal(g35.isNative, true);
  assert.deepEqual(g35.levels, ["off", "low", "medium", "high"]);
  assert.equal(g35.stepOverrides?.off?.label, "Minimal");
  assert.equal(clampThinkingLevel("max", g35), "high");

  const mimo = hydrateThinkingCapability({
    levels: ["off", "high"],
    is_native: true,
    family_name: "MiMo",
    step_override: "mimo_binary",
  });
  assert.equal(mimo.isNative, true);
  assert.deepEqual(mimo.levels, ["off", "high"]);
  assert.equal(mimo.stepOverrides?.high?.label, "Think");
  assert.equal(clampThinkingLevel("low", mimo), "high");
  assert.equal(clampThinkingLevel("off", mimo), "off");

  const fallback = hydrateThinkingCapability(null);
  assert.deepEqual(fallback, DEFAULT_THINKING_CAPABILITY);

  const sanitized = hydrateThinkingCapability({
    levels: ["bogus", "INVALID"],
    is_native: false,
    family_name: "",
  });
  assert.deepEqual(sanitized.levels, ALL_THINKING_LEVELS);
  assert.equal(sanitized.familyName, "Prompt");
});

test("resolveActiveChatModel & formatThinkingBadge work consistently", () => {
  const resolved = resolveActiveChatModel({
    api_provider: "openai",
    base_url: "https://api.openai.com/v1",
    model_id: "gpt-4o-mini",
    persona_id: "warm_companion",
    auto_hide_stealth: false,
    music_reactive: true,
    launch_at_startup: false,
    has_api_key: false,
    agent_mode: true,
    thinking_level: "medium",
    agent_workspace: "",
    ui_language: "zh",
    chat_profile_id: "p2",
    model_profiles: [
      {
        id: "p1",
        name: "Default",
        api_provider: "openai",
        base_url: "https://api.openai.com/v1",
        model_id: "gpt-4o-mini",
        supports_vision: true,
        has_api_key: false,
      },
      {
        id: "p2",
        name: "MiMo",
        api_provider: "openai",
        base_url: "https://api.xiaomimimo.com/v1",
        model_id: "mimo-v2-flash",
        supports_vision: true,
        has_api_key: true,
      },
    ],
  });
  assert.equal(resolved.model_id, "mimo-v2-flash");

  const badgeZh = formatThinkingBadge(
    { levels: ["off", "high"], isNative: true, familyName: "MiMo" },
    "zh"
  );
  assert.equal(badgeZh, "MiMo · 原生");

  const badgeEnPrompt = formatThinkingBadge(
    { levels: ALL_THINKING_LEVELS, isNative: false, familyName: "Prompt" },
    "en"
  );
  assert.equal(badgeEnPrompt, "Prompt · Prompt");

  const o3 = hydrateThinkingCapability({
    levels: ["low", "medium", "high"],
    is_native: true,
    family_name: "OpenAI Reasoning",
  });
  assert.equal(clampThinkingLevel("off", o3), "low");
});
