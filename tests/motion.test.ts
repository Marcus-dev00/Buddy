import test from "node:test";
import assert from "node:assert/strict";
import {
  EYE_POSES,
  createInitialAnimFlags,
  createInitialSpringState,
  headTargetDeg,
  isSideDock,
  stepAllSprings,
  stepSpring,
} from "../src/motion/types.ts";

test("stepSpring converges smoothly toward target without NaN", () => {
  let val = 0;
  let vel = 0;
  for (let i = 0; i < 200; i++) {
    [val, vel] = stepSpring(val, vel, 100, 400, 32, 1 / 60);
  }
  assert.ok(Math.abs(val - 100) < 0.05, `expected convergence near 100, got ${val}`);
  assert.ok(Math.abs(vel) < 0.5);
});

test("dock helpers and stepAllSprings behave consistently", () => {
  assert.equal(isSideDock("left"), true);
  assert.equal(isSideDock("right"), true);
  assert.equal(isSideDock("top"), false);
  assert.equal(isSideDock("bottom"), false);

  assert.equal(headTargetDeg("left"), 90);
  assert.equal(headTargetDeg("right"), -90);
  assert.equal(headTargetDeg("top"), 0);

  const s = createInitialSpringState();
  s.tw = 420;
  s.th = 460;
  stepAllSprings(s, 0.016);
  assert.ok(s.w > 152 && s.h > 42);
  assert.ok(EYE_POSES.open.pillOp === 1 && EYE_POSES.sleep.arcOp > 0);
  assert.ok(EYE_POSES.squeeze.arcOp > 0.8);
  assert.equal(createInitialAnimFlags().idleBehavior, "startup_wake");
});
