// Test-only module. Keep ".test." in the filename to exclude it from SDK archives.
export { default as fc } from "fast-check";

function integer(name: string, fallback: number, min: number): number {
  const raw = process.env[name];
  const value = raw === undefined ? fallback : Number(raw);
  if (!Number.isInteger(value) || value < min || value > 0x7fffffff || raw?.trim() === "")
    throw new RangeError(`Invalid ${name}`);
  return value;
}

// fast-check prints a seed and shrunk case path on failure. Replay one named
// property when specifying a path, because paths depend on the generator.
export const propertyOptions = {
  seed: integer("FC_SEED", 0x4f475245, -0x80000000),
  numRuns: integer("FC_RUNS", 64, 1),
  ...(process.env.FC_PATH ? { path: process.env.FC_PATH } : {}),
};
