# ADR 0004 · Instance updates and shared mesh lifetimes

**English** · [繁體中文](0004-instance-updates.md) · [简体中文](0004-instance-updates.zh-Hans.md)　|　[Documentation](../README.en.md)

Accepted

## Context

A material edit can move an instance to another draw batch. Several actors can also share geometry while changing poses independently. Both cases require a stable way to identify the object being edited.

## Decision

- `updateInstances` takes a `BigUint64Array` of distinct live entity handles from one scene. Rust validates the entire batch before applying changes. Omitted columns preserve their values. Each supplied column has one row per handle.
- `transforms` uses a `Float32Array` of local XYZ position, XYZW quaternion and XYZ scale (10 floats). Euler rows use pitch, yaw and roll in radians (9 floats total). Each node accepts one transform per batch. `materialIds` uses a `Uint32Array` and `visibility` uses a `Uint8Array` of 0 or 1.
- `loadOgreMeshXmlHandles` returns scene-owned handles. `releaseMesh` and `replaceMesh` require all references to be gone, including hidden entities and LODs. A successful replacement returns a new handle to the same slot. The old handle expires.
- The procedural bridge passes `skin_batch` a `Uint8Array` of joint counts for 1–256 consecutive palettes starting at slot 1. Each palette has 1–64 joints. A single `Float32Array` holds 16 finite column-major values per joint without padding. Slot 0 and unused joints in updated slots use identity matrices. Older bridges receive individual `skin` calls.

## Consequences

The renderer can reorder draw rows and upload changed ranges. Only a successful presentation advances the picking snapshot. A CPU vertex edit invalidates shared depth seams for all aliases.

[ADR 0003](0003-animated-instances.en.md) retains its 256-byte job layout. For 2–32 compatible poses sharing a vertex buffer, WebGPU stores the active count at byte offset 132 in the first job. Metal uses tiled workgroups. Android Vulkan can group poses with `OGRE_ANDROID_VULKAN_ANIMATION=1`. Ineligible groups fall back to individual poses. WebGL 2 applies skinning in the vertex shader.
