# ADR 0003 · GPU layout for animated instances

**English** · [繁體中文](0003-animated-instances.md) · [简体中文](0003-animated-instances.zh-Hans.md)　|　[Documentation](../README.en.md)

Accepted

## Context

A mesh can have several joint palettes, material groups and reflections. The Android Vulkan renderer needs to reuse the source geometry without mixing poses or dropping triangles that contribute to a pixel.

## Decision

Keep the 120-byte input vertex and the existing public scene format. A compute dispatch can process up to 32 compatible poses. Each 256-byte job row selects its own palette, transform, morph weights and output offsets. Each 304-byte actor row selects pose data and material parameters.

For eligible single-sample color draws, store the vertex in the low 20 bits of each compacted index and the actor above it. Keep source order within each group. Shadows use the original indices.

## Consequences

Meshes are limited to 2²⁰ vertices on this path. Actor 16 already exceeds the portable 24-bit index range. Use ordinary instancing when full 32-bit draw indices, rasterization guarantees or buffer limits are insufficient. A scheduling decision never changes these formats.
