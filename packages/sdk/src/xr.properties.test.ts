import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { setImmediate as settle } from "node:timers/promises";
import { OgreRoot } from "./engine.js";
import { fc, propertyOptions } from "./property.test.helpers.js";
import { InMemoryEngineBridge } from "./wasm-bridge.js";
import { WebXrController, type WebXrSessionMode } from "./xr/webxr-session.js";

const mode = fc.constantFrom<WebXrSessionMode>("immersive-ar", "immersive-vr", "inline");

// Keep callbacks available after end() to simulate already queued browser events.
class Session {
  endEvent = () => {};
  ends = 0;
  frames: Array<() => void> = [];
  space = {};
  async requestReferenceSpace() { return this.space; }
  addEventListener(_name: string, listener: () => void) { this.endEvent = listener; }
  async end() { this.ends++; }
  requestAnimationFrame(callback: (time: number, frame: object) => void) {
    return this.frames.push(() => callback(0, {
      getViewerPose: (space: unknown) => {
        assert.equal(space, this.space);
        return null;
      },
    }));
  }
}

function installXr(t: TestContext) {
  const original = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "navigator", original);
    else Reflect.deleteProperty(globalThis, "navigator");
  });
  const xr = {
    isSessionSupported: async () => true,
    requestSession: async () => new Session(),
  };
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { xr } });
  return xr;
}

test("property: stale WebXR events never render or schedule a second loop on a replacement session", async t => {
  const xr = installXr(t);
  const action = fc.record({ mode, frames: fc.nat(4), finish: fc.constantFrom("replace", "event", "stop", "during frame") });
  await fc.assert(fc.asyncProperty(fc.array(action, { minLength: 2, maxLength: 9 }), async actions => {
    const bridge = new InMemoryEngineBridge("xr", 80, 80);
    const root = new OgreRoot({ wasmEngine: bridge });
    const controller = new WebXrController(root);
    let renders = 0;
    let duringFrame: (() => void) | undefined;
    bridge.step_frame = () => { duringFrame?.(); return ++renders; };
    const old: Session[] = [];
    try {
      for (const step of actions) {
        const session = new Session();
        xr.requestSession = async () => session;
        assert.equal(await controller.startSession(step.mode), true);
        const before = renders;
        for (const retired of old) {
          retired.endEvent();
          retired.frames[0]?.();
        }
        assert.equal(renders, before);
        for (let i = 0; i < step.frames; i++) session.frames.shift()!();
        assert.equal(renders, before + step.frames);
        assert.equal(session.frames.length, 1);
        if (step.finish === "event") session.endEvent();
        if (step.finish === "stop") await controller.endSession();
        if (step.finish === "during frame") {
          duringFrame = session.endEvent;
          session.frames.shift()!();
          duringFrame = undefined;
          assert.equal(session.frames.length, 0);
        }
        old.push(session);
      }
      await controller.endSession();
      await controller.endSession();
      assert.deepEqual(old.map(s => s.ends), actions.map(a => Number(a.finish === "stop" || a.finish === "replace")));
    } finally {
      root.dispose();
    }
  }), propertyOptions);
});

test("property: ending or replacing pending WebXR startup releases late sessions without adopting stale spaces", async t => {
  const xr = installXr(t);
  await fc.assert(fc.asyncProperty(mode, fc.constantFrom("support", "request", "space"), fc.boolean(),
    async (requested, phase, replace) => {
      const root = new OgreRoot();
      const controller = new WebXrController(root);
      const old = new Session(), next = new Session();
      let release!: () => void;
      const gate = new Promise<void>(resolve => { release = resolve; });
      xr.isSessionSupported = async () => { if (phase === "support") await gate; return true; };
      xr.requestSession = async () => { if (phase === "request") await gate; return old; };
      old.requestReferenceSpace = async () => { if (phase === "space") await gate; return old.space; };
      try {
        const pending = controller.startSession(requested);
        await settle();
        xr.isSessionSupported = async () => true;
        xr.requestSession = async () => next;
        if (replace) assert.ok(await controller.startSession(requested));
        else await controller.endSession();
        release();
        assert.equal(await pending, false);
        assert.equal(old.ends, Number(phase !== "support"));
        assert.equal(old.frames.length, 0);
        assert.equal(next.frames.length, Number(replace));
        if (replace) next.frames.shift()!();
        await controller.endSession();
        assert.equal(next.ends, Number(replace));
      } finally {
        release();
        root.dispose();
      }
    }), propertyOptions);
});

test("property: superseded XR startup cannot affect the normal loop during a pending support probe", async t => {
  const xr = installXr(t);
  const phase = fc.constantFrom("request", "request error", "space", "space error");
  await fc.assert(fc.asyncProperty(mode, phase, fc.constantFrom("replace", "unsupported", "stop"),
    async (requested, pendingPhase, action) => {
      const root = new OgreRoot();
      const controller = new WebXrController(root);
      const old = new Session(), next = new Session();
      let stops = 0;
      root.stopRenderingLoop = () => { stops++; };
      let finish!: () => void, answer!: () => void;
      const late = new Promise<void>(resolve => { finish = resolve; });
      const probe = new Promise<void>(resolve => { answer = resolve; });
      xr.isSessionSupported = async () => true;
      xr.requestSession = async () => {
        if (pendingPhase.startsWith("request")) await late;
        if (pendingPhase === "request error") throw new Error("late request failure");
        return old;
      };
      old.requestReferenceSpace = async () => {
        await late;
        if (pendingPhase === "space error") throw new Error("late space failure");
        return old.space;
      };
      try {
        const pending = controller.startSession(requested);
        await settle();
        xr.isSessionSupported = async () => { await probe; return action === "replace"; };
        xr.requestSession = async () => next;
        const replacement = action === "stop" ? undefined : controller.startSession(requested);
        if (!replacement) await controller.endSession();
        finish();
        assert.equal(await pending, false);
        assert.equal(stops, 0);
        assert.equal(old.ends, Number(pendingPhase !== "request error"));
        assert.equal(old.frames.length, 0);
        answer();
        if (replacement) assert.equal(await replacement, action === "replace");
        assert.equal(stops, Number(action === "replace"));
        assert.equal(next.frames.length, stops);
        await controller.endSession();
        assert.equal(next.ends, stops);
      } finally {
        finish();
        answer();
        root.dispose();
      }
    }), propertyOptions);
});

test("property: current WebXR startup errors propagate and release acquired sessions before retry", async t => {
  const xr = installXr(t);
  const failures = fc.array(fc.constantFrom("request", "space"), { minLength: 1, maxLength: 5 });
  await fc.assert(fc.asyncProperty(mode, failures, async (requested, attempts) => {
    const root = new OgreRoot();
    const controller = new WebXrController(root);
    try {
      for (const phase of attempts) {
        const session = new Session();
        xr.requestSession = async () => {
          if (phase === "request") throw new Error("request unavailable");
          return session;
        };
        session.requestReferenceSpace = async () => { throw new Error("space unavailable"); };
        await assert.rejects(controller.startSession(requested), new RegExp(phase + " unavailable"));
        assert.equal(session.ends, Number(phase === "space"));
        assert.equal(session.frames.length, 0);
      }
      const current = new Session();
      xr.requestSession = async () => current;
      assert.ok(await controller.startSession(requested));
      current.frames.shift()!();
      await controller.endSession();
      assert.equal(current.ends, 1);
    } finally {
      root.dispose();
    }
  }), propertyOptions);
});
