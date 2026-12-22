import {
  mountOgreForReact,
  type MountedOgreSession,
  type OgreMountOptions,
} from "./react.js";

export type { MountedOgreSession, OgreMountOptions };

/**
 * Vue 3 composable/directive-compatible lifecycle mount helper (`onMounted` / `onBeforeUnmount`).
 *
 * Example in Vue 3 `<script setup>`:
 * ```ts
 * let session: MountedOgreSession | null = null;
 * onMounted(() => {
 *   if (canvasEl.value) session = mountOgreForVue(canvasEl.value, { onReady });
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
      sessions.set(el, mountOgreForVue(el, binding.value ?? {}));
    },
    beforeUnmount(el: HTMLCanvasElement) {
      sessions.get(el)?.dispose();
      sessions.delete(el);
    },
  };
}
