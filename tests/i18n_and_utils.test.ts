import test from "node:test";
import assert from "node:assert/strict";
import { UI_STRINGS, getStrings, makeWelcomeGreeting } from "../src/i18n.ts";
import { logUiError, onUiError } from "../src/utils/log.ts";

function collectKeys(obj: Record<string, unknown>, prefix = ""): string[] {
  const keys: string[] = [];
  for (const [k, v] of Object.entries(obj)) {
    const path = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === "object" && !Array.isArray(v)) {
      keys.push(...collectKeys(v as Record<string, unknown>, path));
    } else {
      keys.push(path);
    }
  }
  return keys.sort();
}

test("UI_STRINGS keeps exact key parity between en and zh locales", () => {
  const enKeys = collectKeys(UI_STRINGS.en as unknown as Record<string, unknown>);
  const zhKeys = collectKeys(UI_STRINGS.zh as unknown as Record<string, unknown>);
  assert.deepEqual(zhKeys, enKeys);
  assert.ok(enKeys.length > 50);
});

test("getStrings and makeWelcomeGreeting return non-empty localized copy", () => {
  assert.equal(getStrings("en").tabs.chat, "Chat");
  assert.equal(getStrings("zh").tabs.chat, "对话");
  assert.ok(makeWelcomeGreeting("en").length > 5);
  assert.ok(makeWelcomeGreeting("zh").length > 3);
});

test("logUiError and onUiError forward warnings with context prefix", () => {
  const captured: unknown[][] = [];
  const origWarn = console.warn;
  console.warn = (...args: unknown[]) => {
    captured.push(args);
  };
  try {
    logUiError("unit_test", "boom");
    onUiError("async_op")(new Error("failed"));
  } finally {
    console.warn = origWarn;
  }
  assert.equal(captured.length, 2);
  assert.equal(captured[0][0], "[Buddy:unit_test]");
  assert.equal(captured[0][1], "boom");
  assert.equal(captured[1][0], "[Buddy:async_op]");
  assert.ok(captured[1][1] instanceof Error);
});
