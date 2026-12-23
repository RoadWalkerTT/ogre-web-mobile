import {
  mountOgreForReact,
  type MountedOgreSession,
  type OgreMountOptions,
} from "./react.js";

export type { MountedOgreSession, OgreMountOptions };

/**
 * Vue 3 composable/directive-compatible lifecycle mount helper (`onMounted` / `onBeforeUnmount`).
 *
 * When `"auto"` WebGPU fallback swaps in a fresh `<canvas>`, all input listeners, orbit controls,
 * `ResizeObserver`, and teardown bind to the active canvas, and `dispose()` restores any default
 * DOM replacement so Vue unmount reconciliation stays clean. Pass `onCanvasReplaced` or
 * `createFallbackCanvas` when coordinating a custom framework-owned canvas ref.
 *
 * Example in Vue 3 `<script setup>`:
 * ```ts
 * let session: MountedOgreSession | null = null;
 * onMounted(() => {
 *   if (canvasEl.value) {
 *     session = mountOgreForVue(canvasEl.value, {
 *       onCanvasReplaced: (fresh) => { canvasEl.value = fresh; },
 *       onReady,
 *     });
 *   }
 * });
 * onBeforeUnmount(() => session?.dispose());
 * ```
 */
export function mountOgreForVue(
  canvas: HTMLCanvasElement,
  options: OgreMountOptions = {}
): MountedOgreSession {
  return mountOgreForReact(canvas, options);
}

/**
 * Minimal Vue 3 custom directive definition (`v-ogre="{ onReady, onFrame }"`).
 */
export function createOgreVueDirective() {
  const sessions = new WeakMap<HTMLCanvasElement, MountedOgreSession>();
  return {
    mounted(el: HTMLCanvasElement, binding: { value?: OgreMountOptions }) {
      const opts = binding.value ?? {};
      const session = mountOgreForVue(el, {
        ...opts,
        onCanvasReplaced: (fresh, oldCanvas) => {
          sessions.set(fresh, session);
          opts.onCanvasReplaced?.(fresh, oldCanvas);
        },
      });
      sessions.set(el, session);
    },
    beforeUnmount(el: HTMLCanvasElement) {
      const session = sessions.get(el);
      if (session) {
        const active = session.canvas;
        session.dispose();
        sessions.delete(el);
        sessions.delete(active);
      }
    },
  };
}
