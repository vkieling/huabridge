/** Shared chart maths: nice ticks on round steps and evenly spaced label indices. */

export function niceTicks(max: number, count = 4): number[] {
  if (!Number.isFinite(max) || max <= 0) return [0, 1];
  const rough = max / count;
  const magnitude = 10 ** Math.floor(Math.log10(rough));
  const normalised = rough / magnitude;
  const step =
    normalised <= 1 ? 1 : normalised <= 2 ? 2 : normalised <= 2.5 ? 2.5 : normalised <= 5 ? 5 : 10;
  const increment = step * magnitude;
  const ticks: number[] = [];
  for (let value = 0; value <= max + increment * 0.001; value += increment) {
    ticks.push(Number(value.toFixed(6)));
  }
  if (ticks.at(-1) !== max) ticks.push(Number((ticks.at(-1) ?? 0) + increment));
  return ticks;
}

export function labelIndices(count: number, wanted = 6): number[] {
  if (count <= wanted) return Array.from({ length: count }, (_, index) => index);
  const step = Math.ceil(count / wanted);
  const indices: number[] = [];
  for (let index = 0; index < count; index += step) indices.push(index);
  if (indices.at(-1) !== count - 1) indices.push(count - 1);
  return indices;
}

export function scale(value: number, min: number, max: number, pixels: number): number {
  if (max === min) return 0;
  return ((value - min) / (max - min)) * pixels;
}

export function readCssVar(name: string, fallback: string): string {
  if (typeof window === "undefined") return fallback;
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return value.length > 0 ? value : fallback;
}
