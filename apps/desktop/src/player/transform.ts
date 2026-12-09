// SPDX-License-Identifier: AGPL-3.0-only
// The export (FFmpeg) is the exact result; this follows it closely.

/** Percent of the frame, degrees, percent. */
export interface TransformValues {
  x: number;
  y: number;
  scale: number;
  rotation: number;
  opacity: number;
  crop_left: number;
  crop_right: number;
  crop_top: number;
  crop_bottom: number;
}

export type TransformProp = keyof TransformValues;
export type Blend = "normal" | "multiply" | "screen" | "overlay" | "soft-light" | "add" | "difference";

export const BLENDS: readonly Blend[] = ["normal", "multiply", "screen", "overlay", "soft-light", "add", "difference"];

export const DEFAULTS: TransformValues = {
  x: 0,
  y: 0,
  scale: 100,
  rotation: 0,
  opacity: 100,
  crop_left: 0,
  crop_right: 0,
  crop_top: 0,
  crop_bottom: 0,
};

const PROPS = Object.keys(DEFAULTS) as TransformProp[];

export interface Keyframe {
  at: number;
  values: Partial<TransformValues>;
}

export interface ClipTransform {
  base: TransformValues;
  blend: Blend;
  keyframes: Keyframe[];
}

export const IDENTITY: ClipTransform = { base: DEFAULTS, blend: "normal", keyframes: [] };

/** What the engine's timeline JSON carries: `transform {x, y, scale, rotation, opacity, crop {…}, blend}` and `keyframes [{at, values}]`. */
export interface EngineValues {
  x?: number | null;
  y?: number | null;
  scale?: number | null;
  rotation?: number | null;
  opacity?: number | null;
  crop?: { left?: number | null; right?: number | null; top?: number | null; bottom?: number | null } | null;
  crop_left?: number | null;
  crop_right?: number | null;
  crop_top?: number | null;
  crop_bottom?: number | null;
  blend?: string | null;
}

/** `crop.left` becomes `crop_left`. */
export function flatten(v: EngineValues | null | undefined): Partial<TransformValues> {
  const out: Partial<TransformValues> = {};
  if (!v) return out;
  const set = (k: TransformProp, n: number | null | undefined) => {
    if (typeof n === "number" && Number.isFinite(n)) out[k] = n;
  };
  set("x", v.x);
  set("y", v.y);
  set("scale", v.scale);
  set("rotation", v.rotation);
  set("opacity", v.opacity);
  set("crop_left", v.crop?.left ?? v.crop_left);
  set("crop_right", v.crop?.right ?? v.crop_right);
  set("crop_top", v.crop?.top ?? v.crop_top);
  set("crop_bottom", v.crop?.bottom ?? v.crop_bottom);
  return out;
}

function blendOf(name: string | null | undefined): Blend {
  return BLENDS.find((b) => b === name) ?? "normal";
}

/** Missing parts are the defaults. */
export function fromEngine(transform: EngineValues | null | undefined, keyframes: { at: number; values: EngineValues }[] | null | undefined): ClipTransform {
  if (!transform && !keyframes?.length) return IDENTITY;
  return {
    base: { ...DEFAULTS, ...flatten(transform) },
    blend: blendOf(transform?.blend),
    keyframes: (keyframes ?? []).map((k) => ({ at: k.at, values: flatten(k.values) })).sort((a, b) => a.at - b.at),
  };
}

export function keysFor(ct: ClipTransform, prop: TransformProp): { at: number; value: number }[] {
  const out: { at: number; value: number }[] = [];
  for (const k of ct.keyframes) {
    const v = k.values[prop];
    if (v !== undefined) out.push({ at: k.at, value: v });
  }
  return out;
}

/**
 * With keyframes: the first one's value before it, the last one's after it,
 * and a straight line between the two around `t`.
 */
export function valueAt(ct: ClipTransform, prop: TransformProp, t: number): number {
  const keys = keysFor(ct, prop);
  if (keys.length === 0) return ct.base[prop];
  if (t <= keys[0]!.at) return keys[0]!.value;
  const last = keys[keys.length - 1]!;
  if (t >= last.at) return last.value;
  for (let i = 0; i < keys.length - 1; i++) {
    const a = keys[i]!;
    const b = keys[i + 1]!;
    if (t <= b.at) {
      const span = b.at - a.at;
      return span > 0 ? a.value + ((b.value - a.value) * (t - a.at)) / span : b.value;
    }
  }
  return last.value;
}

export function valuesAt(ct: ClipTransform, t: number): TransformValues {
  if (ct.keyframes.length === 0) return ct.base;
  const out = { ...ct.base };
  for (const p of PROPS) out[p] = valueAt(ct, p, t);
  return out;
}

/** `tolerance` in seconds (half a frame). */
export function keyAt(ct: ClipTransform, prop: TransformProp, t: number, tolerance: number): { at: number; value: number } | null {
  return keysFor(ct, prop).find((k) => Math.abs(k.at - t) <= tolerance) ?? null;
}

export function isIdentity(ct: ClipTransform): boolean {
  return ct.blend === "normal" && ct.keyframes.length === 0 && PROPS.every((p) => ct.base[p] === DEFAULTS[p]);
}

/** Empty strings clear a property, so an untouched clip gets no layer of its own. */
export interface TransformCss {
  transform: string;
  clipPath: string;
  /** Opacity as a filter, so it multiplies with the player's own opacity (dissolves, a clip coming on). */
  filter: string;
  mixBlendMode: string;
}

const round = (n: number, places = 3) => {
  const f = 10 ** places;
  return Math.round(n * f) / f;
};

/**
 * Values as CSS on a layer that covers the frame: the crop clips the picture
 * first, then it scales and rotates about the frame's centre and moves by a
 * percent of the frame (a layer's own box is the frame, so translate's
 * percentages are the frame's).
 */
export function toCss(v: TransformValues, blend: Blend): TransformCss {
  const moved = v.x !== 0 || v.y !== 0;
  const parts: string[] = [];
  if (moved) parts.push(`translate(${round(v.x)}%, ${round(v.y)}%)`);
  if (v.rotation !== 0) parts.push(`rotate(${round(v.rotation)}deg)`);
  if (v.scale !== 100) parts.push(`scale(${round(v.scale / 100, 4)})`);
  const cropped = v.crop_top > 0 || v.crop_right > 0 || v.crop_bottom > 0 || v.crop_left > 0;
  const opacity = Math.min(100, Math.max(0, v.opacity));
  return {
    transform: parts.join(" "),
    clipPath: cropped ? `inset(${round(v.crop_top)}% ${round(v.crop_right)}% ${round(v.crop_bottom)}% ${round(v.crop_left)}%)` : "",
    filter: opacity < 100 ? `opacity(${round(opacity / 100, 4)})` : "",
    mixBlendMode: blend === "normal" ? "" : blend === "add" ? "plus-lighter" : blend,
  };
}
