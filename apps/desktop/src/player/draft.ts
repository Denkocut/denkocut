// SPDX-License-Identifier: AGPL-3.0-only
// A grade the engine hasn't made a LUT for yet (a Color slider mid-drag, or a
// change whose LUT is loading): the preview keeps the LUT it has and adds a
// small correction for the difference, using the engine's own formulas
// (lut.rs `Tone::apply`). Applied after the LUT rather than inside it, it is an
// approximation, good enough to follow a slider. Curves, wheels, HSL, looks and
// tonal ranges show only when the engine's LUT arrives.

/** In the engine's units. */
export interface Basic {
  /** Stops, −4 to 4. */
  exposure: number;
  /** −100 to 100 each; 0 leaves the picture alone. */
  contrast: number;
  saturation: number;
  /** Warmer (+) or cooler (−). */
  temperature: number;
  /** More magenta (+) or greener (−). */
  tint: number;
}

export const NEUTRAL: Basic = { exposure: 0, contrast: 0, saturation: 0, temperature: 0, tint: 0 };

const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);

/** Anything missing is neutral. */
export function basicOf(grade: Record<string, unknown> | null | undefined): Basic {
  if (!grade) return NEUTRAL;
  return { exposure: num(grade.exposure), contrast: num(grade.contrast), saturation: num(grade.saturation), temperature: num(grade.temperature), tint: num(grade.tint) };
}

/** Rec. 709 luma weights. */
const LUMA: readonly [number, number, number] = [0.2126, 0.7152, 0.0722];
/** Rec. 709 signal of 18% grey, where the engine's contrast turns. */
export const PIVOT = 0.409;

/** The engine's exposure and white balance: gains on linear light, grey keeping its brightness. */
function gains(b: Basic): [number, number, number] {
  const t = b.temperature / 100;
  const g: [number, number, number] = [Math.pow(2, 0.3 * t), Math.pow(2, (-0.3 * b.tint) / 100), Math.pow(2, -0.3 * t)];
  const k = LUMA[0] * g[0] + LUMA[1] * g[1] + LUMA[2] * g[2];
  const e = Math.pow(2, b.exposure);
  return [(e * g[0]) / k, (e * g[1]) / k, (e * g[2]) / k];
}

/**
 * From the grade the preview has a LUT for (`shown`) to the one wanted,
 * written into `out`: three linear gains, the contrast factor and the
 * saturation factor. Returns false when there's nothing to correct, so the
 * shader can skip it.
 */
export function correction(shown: Basic, wanted: Basic, out: Float32Array): boolean {
  const a = gains(shown);
  const b = gains(wanted);
  for (let c = 0; c < 3; c++) out[c] = b[c]! / a[c]!;
  out[3] = Math.pow(2, (wanted.contrast - shown.contrast) / 100);
  const sa = Math.max(0, 1 + shown.saturation / 100);
  const sb = Math.max(0, 1 + wanted.saturation / 100);
  out[4] = sa > 0 ? sb / sa : sb;
  return [out[0]!, out[1]!, out[2]!, out[3], out[4]].some((v) => Math.abs(v - 1) > 1e-6);
}

export function oetf709(l: number): number {
  if (l < 0) return -oetf709(-l);
  return l < 0.018 ? 4.5 * l : 1.099 * Math.pow(l, 0.45) - 0.099;
}

export function inverseOetf709(v: number): number {
  if (v < 0) return -inverseOetf709(-v);
  return v < 0.081 ? v / 4.5 : Math.pow((v + 0.099) / 1.099, 1 / 0.45);
}

/** What the correction does to one colour (Rec. 709 signal, 0 to 1): the shader's maths, for tests. */
export function applyCorrection(m: Float32Array, rgb: [number, number, number]): [number, number, number] {
  let c = rgb.map((v, i) => oetf709(inverseOetf709(v) * m[i]!));
  c = c.map((v) => PIVOT + (v - PIVOT) * m[3]!);
  const y = LUMA[0] * c[0]! + LUMA[1] * c[1]! + LUMA[2] * c[2]!;
  return c.map((v) => y + (v - y) * m[4]!) as [number, number, number];
}
