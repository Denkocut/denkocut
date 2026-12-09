// SPDX-License-Identifier: AGPL-3.0-only

import type { Target, TimelineV2 } from "../../engine/timeline";
import { baseName, clockShort } from "../../lib/format";
import { clipsOnTrack, findItem, segmentOf } from "../../state/selection";
import type { Selection } from "../../state/store";

export const LOOKS = ["none", "natural", "warm", "cool", "punchy", "muted", "film"] as const;
export type Look = (typeof LOOKS)[number];
export const SPACES = ["rec709", "slog3", "vlog", "clog3", "logc3", "flog", "hlg", "pq"] as const;
export type Space = (typeof SPACES)[number];
export const LUT_INPUTS = ["rec709", "camera"] as const;
export type LutInput = (typeof LUT_INPUTS)[number];
export const WHEELS = ["shadows", "midtones", "highlights"] as const;
export type WheelId = (typeof WHEELS)[number];
export const CHANNELS = ["luma", "red", "green", "blue"] as const;
export type Channel = (typeof CHANNELS)[number];
export const RANGES = ["reds", "oranges", "yellows", "greens", "cyans", "blues", "purples", "magentas"] as const;
export type Range = (typeof RANGES)[number];

/** The sliders that are one number each, with the engine's ranges. */
export const SCALARS = {
  exposure: { min: -4, max: 4, neutral: 0 },
  contrast: { min: -100, max: 100, neutral: 0 },
  saturation: { min: -100, max: 100, neutral: 0 },
  temperature: { min: -100, max: 100, neutral: 0 },
  tint: { min: -100, max: 100, neutral: 0 },
  highlights: { min: -100, max: 100, neutral: 0 },
  shadows: { min: -100, max: 100, neutral: 0 },
  whites: { min: -100, max: 100, neutral: 0 },
  blacks: { min: -100, max: 100, neutral: 0 },
  vibrance: { min: -100, max: 100, neutral: 0 },
  density: { min: 0, max: 100, neutral: 0 },
  denoise: { min: 0, max: 100, neutral: 0 },
  clarity: { min: 0, max: 100, neutral: 0 },
  /** Stops on the main face alone, and around it (engine: lut.rs face_weight). */
  face_exposure: { min: -2, max: 2, neutral: 0 },
  background_exposure: { min: -2, max: 2, neutral: 0 },
  sharpen: { min: 0, max: 100, neutral: 0 },
  grain: { min: 0, max: 100, neutral: 0 },
  fade: { min: 0, max: 100, neutral: 0 },
  intensity: { min: 0, max: 100, neutral: 100 },
  look_strength: { min: 0, max: 100, neutral: 100 },
} as const;
export type ScalarKey = keyof typeof SCALARS;

/** A curve point: input and output, 0–100. The ends (0,0) and (100,100) are fixed and not listed. */
export type Point = [number, number];
export interface Puck {
  /** Toward blue (+) or yellow (−), −1–1. */
  x: number;
  /** Toward red (+) or cyan (−), −1–1. */
  y: number;
  /** Brightness of the range, −1–1. */
  l: number;
}
export interface HslShift {
  h: number;
  s: number;
  l: number;
}
/** A change to skin tones alone: stops, saturation, and hue in degrees (− redder, + more yellow). */
export interface SkinTone {
  exposure: number;
  saturation: number;
  hue: number;
}
export interface Vignette {
  amount: number;
  feather: number;
  roundness: number;
}

export type Grade = Record<ScalarKey, number> & {
  look: Look;
  wheels: Record<WheelId, Puck>;
  curves: Record<Channel, Point[]>;
  hsl: Record<Range, HslShift>;
  skin_protect: boolean;
  skin: SkinTone;
  rolloff: boolean;
  vignette: Vignette;
  color_space: Space;
  lut: string | null;
  /** What the LUT is made for: normal pictures, or a camera's log as recorded. */
  lut_input: LutInput;
};

const record = <K extends string, V>(keys: readonly K[], make: () => V) => Object.fromEntries(keys.map((k) => [k, make()])) as Record<K, V>;

export function neutralGrade(): Grade {
  const scalars = Object.fromEntries(Object.entries(SCALARS).map(([k, v]) => [k, v.neutral])) as Record<ScalarKey, number>;
  return {
    ...scalars,
    look: "none",
    wheels: record(WHEELS, () => ({ x: 0, y: 0, l: 0 })),
    curves: record(CHANNELS, () => []),
    hsl: record(RANGES, () => ({ h: 0, s: 0, l: 0 })),
    skin_protect: false,
    skin: { exposure: 0, saturation: 0, hue: 0 },
    rolloff: false,
    vignette: { amount: 0, feather: 50, roundness: 50 },
    color_space: "rec709",
    lut: null,
    lut_input: "rec709",
  };
}

export type GradePatch = Partial<Omit<Grade, "wheels" | "curves" | "hsl">> & {
  wheels?: Partial<Record<WheelId, Puck>>;
  curves?: Partial<Record<Channel, Point[]>>;
  hsl?: Partial<Record<Range, HslShift>>;
};

export function applyPatch(grade: Grade, patch: GradePatch | null | undefined): Grade {
  if (!patch) return grade;
  const { wheels, curves, hsl, ...rest } = patch;
  return {
    ...grade,
    ...rest,
    wheels: { ...grade.wheels, ...wheels },
    curves: { ...grade.curves, ...curves },
    hsl: { ...grade.hsl, ...hsl },
  };
}

const num = (v: unknown): number | null => {
  const n = typeof v === "string" && v.trim() !== "" ? Number(v) : v;
  return typeof n === "number" && Number.isFinite(n) ? n : null;
};
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const oneOf = <T extends string>(list: readonly T[], v: unknown): T | null => (typeof v === "string" && (list as readonly string[]).includes(v) ? (v as T) : null);

/** "shadows:0.1,-0.2,0" → ["shadows", [0.1, -0.2, 0]]. */
function keyed(entry: string): [string, string] {
  const at = entry.indexOf(":");
  return at < 0 ? [entry.trim(), ""] : [entry.slice(0, at).trim(), entry.slice(at + 1).trim()];
}

function entries(v: unknown): [string, unknown][] {
  if (Array.isArray(v)) return v.filter((e): e is string => typeof e === "string").map(keyed);
  return isObject(v) ? Object.entries(v) : [];
}

function triple(v: unknown, names: [string, string, string]): [number, number, number] | null {
  const parts = typeof v === "string" ? v.split(",").map(num) : Array.isArray(v) ? v.map(num) : isObject(v) ? names.map((n) => num(v[n])) : [];
  return parts.length === 3 && parts.every((p) => p !== null) ? (parts as [number, number, number]) : null;
}

function points(v: unknown): Point[] | null {
  // "25/20,75/80", [[25,20],[75,80]], [{x,y}] or [{input,output}].
  const raw = typeof v === "string" ? (v ? v.split(",").map((p) => p.split("/")) : []) : Array.isArray(v) ? v : null;
  if (!raw) return null;
  const out: Point[] = [];
  for (const p of raw) {
    const pair: [number | null, number | null] = Array.isArray(p) ? [num(p[0]), num(p[1])] : isObject(p) ? [num(p.x ?? p.input), num(p.y ?? p.output)] : [null, null];
    if (pair[0] === null || pair[1] === null) return null;
    out.push([clamp(pair[0], 0, 100), clamp(pair[1], 0, 100)]);
  }
  return out.filter(([x, y]) => !((x === 0 && y === 0) || (x === 100 && y === 100))).sort((a, b) => a[0] - b[0]);
}

/**
 * A clip's grade as the timeline reports it, read loosely: snake_case values
 * as the `grade` command takes them (wheels, curves and ranges as "name:…"
 * lists) or as nested objects. Anything missing or odd reads as neutral, so a
 * new engine field never breaks the panel.
 */
export function parseGrade(raw: unknown): Grade {
  const g = neutralGrade();
  if (!isObject(raw)) return g;
  for (const [key, spec] of Object.entries(SCALARS) as [ScalarKey, (typeof SCALARS)[ScalarKey]][]) {
    const v = num(raw[key]);
    if (v !== null) g[key] = clamp(v, spec.min, spec.max);
  }
  g.look = oneOf(LOOKS, raw.look) ?? g.look;
  g.color_space = oneOf(SPACES, raw.color_space) ?? g.color_space;
  g.lut_input = oneOf(LUT_INPUTS, raw.lut_input) ?? g.lut_input;
  if (typeof raw.skin_protect === "boolean") g.skin_protect = raw.skin_protect;
  if (typeof raw.rolloff === "boolean") g.rolloff = raw.rolloff;
  const skin = triple(raw.skin, ["exposure", "saturation", "hue"]);
  if (skin) g.skin = { exposure: clamp(skin[0], -2, 2), saturation: clamp(skin[1], -100, 100), hue: clamp(skin[2], -30, 30) };
  if (typeof raw.lut === "string" && raw.lut && raw.lut !== "none") g.lut = raw.lut;
  for (const [name, v] of entries(raw.wheel ?? raw.wheels)) {
    const t = triple(v, ["x", "y", "l"]);
    const id = oneOf(WHEELS, name);
    if (id && t) g.wheels[id] = { x: clamp(t[0], -1, 1), y: clamp(t[1], -1, 1), l: clamp(t[2], -1, 1) };
  }
  for (const [name, v] of entries(raw.curve ?? raw.curves)) {
    const id = oneOf(CHANNELS, name);
    const p = points(v);
    if (id && p) g.curves[id] = p;
  }
  for (const [name, v] of entries(raw.hsl)) {
    const t = triple(v, ["h", "s", "l"]);
    const id = oneOf(RANGES, name);
    if (id && t) g.hsl[id] = { h: clamp(t[0], -30, 30), s: clamp(t[1], -100, 100), l: clamp(t[2], -100, 100) };
  }
  const vig = triple(raw.vignette, ["amount", "feather", "roundness"]);
  if (vig) g.vignette = { amount: clamp(vig[0], 0, 100), feather: clamp(vig[1], 0, 100), roundness: clamp(vig[2], 0, 100) };
  return g;
}

/** A number as the engine reads it: at most 3 decimals, no "-0". */
const n3 = (v: number) => String(Math.round(v * 1000) / 1000 || 0);

export function gradeArgs(patch: GradePatch): Record<string, unknown> {
  const { wheels, curves, hsl, vignette, lut, skin, ...rest } = patch;
  const args: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(rest)) args[k] = typeof v === "number" ? Number(n3(v)) : v;
  if (lut !== undefined) args.lut = lut ?? "none";
  if (skin) args.skin = [skin.exposure, skin.saturation, skin.hue].map(n3).join(",");
  if (vignette) args.vignette = [vignette.amount, vignette.feather, vignette.roundness].map(n3).join(",");
  const list = <V>(rec: Partial<Record<string, V>> | undefined, text: (v: V) => string) =>
    Object.entries(rec ?? {}).flatMap(([k, v]) => (v === undefined ? [] : [`${k}:${text(v)}`]));
  const w = list(wheels, (p: Puck) => [p.x, p.y, p.l].map(n3).join(","));
  const c = list(curves, (p: Point[]) => p.map(([x, y]) => `${n3(x)}/${n3(y)}`).join(","));
  const h = list(hsl, (s: HslShift) => [s.h, s.s, s.l].map(n3).join(","));
  if (w.length) args.wheel = w;
  if (c.length) args.curve = c;
  if (h.length) args.hsl = h;
  return args;
}

/** All the clips in one `grade` command, so they're one change and one undo. */
export function gradePlaces(clips: { target: Target }[]): { at?: number[]; item?: string[] } {
  const at = clips.flatMap((c) => ("at" in c.target ? [c.target.at] : []));
  const item = clips.flatMap((c) => ("item" in c.target ? [c.target.item] : []));
  return { ...(at.length ? { at } : {}), ...(item.length ? { item } : {}) };
}

const samePuck = (a: Puck, b: Puck) => a.x === b.x && a.y === b.y && a.l === b.l;
const sameShift = (a: HslShift, b: HslShift) => a.h === b.h && a.s === b.s && a.l === b.l;

export function changedSections(g: Grade): Record<SectionId, boolean> {
  const n = neutralGrade();
  const any = (keys: ScalarKey[]) => keys.some((k) => g[k] !== n[k]);
  return {
    look: g.look !== "none" || g.intensity !== 100 || g.look_strength !== 100,
    basic: any(["exposure", "contrast", "saturation", "temperature", "tint", "highlights", "shadows", "whites", "blacks", "vibrance"]),
    wheels: WHEELS.some((w) => !samePuck(g.wheels[w], n.wheels[w])),
    curves: CHANNELS.some((c) => g.curves[c].length > 0),
    hsl: RANGES.some((r) => !sameShift(g.hsl[r], n.hsl[r])),
    skin: g.skin_protect || g.skin.exposure !== 0 || g.skin.saturation !== 0 || g.skin.hue !== 0 || any(["face_exposure", "background_exposure"]),
    detail: g.vignette.amount > 0 || g.rolloff || any(["density", "denoise", "clarity", "sharpen", "grain", "fade"]),
    footage: g.color_space !== "rec709" || g.lut !== null,
  };
}

export type SectionId = "look" | "basic" | "wheels" | "curves" | "hsl" | "skin" | "detail" | "footage";

export function isNeutral(g: Grade): boolean {
  return !Object.values(changedSections(g)).some(Boolean);
}

export interface GradeClip {
  key: string;
  /** What the `grade` command takes: `at` for a piece (any time inside it), `item` for a placed one. */
  target: Target;
  media: string;
  file: string;
  track: string;
  start: number;
  end: number;
  grade: Grade;
  graded: boolean;
  locked: boolean;
  waiting: boolean;
  /** A face was found in it, so face and background exposure apply. */
  face: boolean;
}

export type Ungradeable = "nothing" | "sound" | "gap" | "other";

/** The selected clips that have a picture, in the order they were picked; a picked track's in time order. */
export function gradeClips(tl: TimelineV2, picked: (Selection | null)[]): GradeClip[] {
  const out: GradeClip[] = [];
  const mainLocked = tl.tracks.some((t) => t.id === "v1" && t.locked);
  for (const sel of picked.flatMap((p) => (p?.kind === "track" ? clipsOnTrack(tl, p.id) : [p]))) {
    if (sel?.kind === "piece" && sel.side !== "sound") {
      const s = segmentOf(tl, sel);
      if (!s || s.kind === "gap") continue;
      out.push({
        key: `piece:${s.media_id}@${s.src_start}@${s.out_start}`,
        target: { at: (s.out_start + s.out_end) / 2 },
        media: s.media_id,
        file: baseName(s.file),
        track: tl.tracks.find((t) => t.id === "v1")?.name ?? "V1",
        start: s.out_start,
        end: s.out_end,
        grade: parseGrade(s.grade),
        graded: s.graded ?? false,
        locked: mainLocked,
        waiting: false,
        face: Boolean(s.face),
      });
    } else if (sel?.kind === "placed") {
      const found = findItem(tl, sel.id);
      if (!found || found.item.media_kind === "audio") continue;
      const { item, track } = found;
      out.push({
        key: `item:${item.id}`,
        target: { item: item.id },
        media: item.media_id,
        file: baseName(item.file),
        track: track.name,
        start: item.out_start,
        end: item.out_end,
        grade: parseGrade(item.grade),
        graded: item.graded ?? false,
        locked: track.locked,
        waiting: item.status === "proposed",
        face: false,
      });
    }
  }
  return out.filter((c, i) => out.findIndex((d) => d.key === c.key) === i);
}

export function whyUngradeable(tl: TimelineV2, sel: Selection | null): Ungradeable {
  if (!sel) return "nothing";
  if (sel.kind === "gap") return "gap";
  if (sel.kind === "placed") return findItem(tl, sel.id)?.item.media_kind === "audio" ? "sound" : "nothing";
  if (sel.kind === "piece" && sel.side === "sound") return "sound";
  if (sel.kind === "track") return sel.id === "a1" || tl.tracks.find((t) => t.id === sel.id)?.kind === "audio" ? "sound" : "nothing";
  return sel.kind === "piece" ? "nothing" : "other";
}

export function targetText(clips: Pick<GradeClip, "file" | "track" | "start" | "end">[], track?: string): { name: string; meta: string } {
  if (clips.length === 0) return { name: "No clip selected", meta: "" };
  if (track) return { name: `Every clip on ${track}`, meta: clips.length === 1 ? "1 clip" : `${clips.length} clips` };
  if (clips.length > 1) return { name: `${clips.length} clips`, meta: "Each change goes on all of them" };
  const c = clips[0]!;
  return { name: c.file, meta: `${c.track}, ${clockShort(c.start)}–${clockShort(c.end)}` };
}

export function pictureClips(tl: TimelineV2): Selection[] {
  const list: { at: number; order: number; sel: Selection }[] = [];
  for (const s of tl.segments) {
    if (s.kind === "gap") continue;
    list.push({ at: s.out_start, order: 0, sel: { kind: "piece", media: s.media_id, from: s.src_start, to: s.src_end, file: s.file, at: (s.out_start + s.out_end) / 2 } });
  }
  for (const t of tl.tracks) {
    if (t.kind !== "video" || t.id === "v1") continue;
    for (const i of t.items) if (i.media_kind !== "audio") list.push({ at: i.out_start, order: 1, sel: { kind: "placed", id: i.id } });
  }
  return list.sort((a, b) => a.at - b.at || a.order - b.order).map((x) => x.sel);
}

const VALUE_NAMES: Record<string, string> = {
  exposure: "exposure",
  contrast: "contrast",
  saturation: "saturation",
  temperature: "temperature",
  tint: "tint",
  highlights: "highlights",
  shadows: "shadows",
  whites: "whites",
  blacks: "blacks",
  vibrance: "vibrance",
};

export function describeMatch(values: Record<string, unknown>): string {
  const parts: string[] = [];
  for (const [key, name] of Object.entries(VALUE_NAMES)) {
    const v = num(values[key]);
    if (v === null || Math.abs(v) < 0.005) continue;
    const text = key === "exposure" ? String(Math.round(Math.abs(v) * 100) / 100) : String(Math.round(Math.abs(v)));
    if (text === "0") continue;
    parts.push(`${name} ${v > 0 ? "+" : "−"}${text}${key === "exposure" ? " stops" : ""}`);
  }
  const skin = num(values.skin_hue);
  if (skin !== null && Math.round(skin) !== 0) parts.push(`skin hue ${skin > 0 ? "+" : "−"}${Math.round(Math.abs(skin))}°`);
  if (parts.length === 0) return Object.keys(values).length ? "Small color corrections" : "Already matches";
  const s = parts.join(", ");
  return s.charAt(0).toUpperCase() + s.slice(1);
}

interface Op {
  type: string;
  media_id?: string | null;
  /** `set_grade` names its clip as `media`, or a stretch of footage as `range`. */
  media?: string | null;
  range?: { media_id: string } | null;
  steps?: Op[] | null;
}

export function waitingGrade(proposals: { id: string; status: string; operation: Op }[], media: string): string | null {
  const touches = (op: Op): boolean => {
    const named = op.media ?? op.range?.media_id ?? op.media_id;
    return (/grade/i.test(op.type) && (!named || named === media)) || (op.steps ?? []).some(touches);
  };
  const found = proposals.find((p) => p.status === "proposed" && touches(p.operation));
  return found?.id ?? null;
}

/**
 * A pointer on a wheel, as offsets in pixels from its centre (screen y runs
 * down) and the wheel's radius, to the puck: x toward blue, y toward red
 * (the vectorscope's axes).
 */
export function puckFromPointer(dx: number, dy: number, radius: number): { x: number; y: number } {
  if (radius <= 0) return { x: 0, y: 0 };
  let x = dx / radius;
  let y = -dy / radius;
  const d = Math.hypot(x, y);
  if (d > 1) {
    x /= d;
    y /= d;
  }
  return { x: Math.round(x * 100) / 100 || 0, y: Math.round(y * 100) / 100 || 0 };
}

/** Where the puck sits on the wheel, in percent from its top-left corner. */
export function puckPosition(p: { x: number; y: number }): { left: number; top: number } {
  return { left: 50 + p.x * 50, top: 50 - p.y * 50 };
}

export function nudgePuck(p: { x: number; y: number }, key: string, big: boolean): { x: number; y: number } | null {
  const step = big ? 0.1 : 0.02;
  const d = ({ ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] } as Record<string, [number, number]>)[key];
  if (!d) return null;
  return puckFromPointer(p.x + d[0], -(p.y + d[1]), 1);
}

/** The vectorscope's colour targets, as angles from the blue axis (counter-clockwise). */
const HUE_ANGLES: [string, number][] = [
  ["red", 103],
  ["magenta", 61],
  ["blue", 347],
  ["cyan", 283],
  ["green", 241],
  ["yellow", 167],
];

export function puckText(p: { x: number; y: number }): string {
  const amount = Math.round(Math.min(1, Math.hypot(p.x, p.y)) * 100);
  if (amount === 0) return "Neutral";
  const angle = ((Math.atan2(p.y, p.x) * 180) / Math.PI + 360) % 360;
  const gap = (a: number) => Math.min(Math.abs(a - angle), 360 - Math.abs(a - angle));
  const [hue] = HUE_ANGLES.reduce((best, h) => (gap(h[1]) < gap(best[1]) ? h : best));
  return `Toward ${hue}, ${amount}%`;
}

/** The colour a puck at (x, y) on the rim pushes toward, as sRGB 0–255 (Rec.709 luma 0.5, kept calm). */
export function wheelColor(x: number, y: number): [number, number, number] {
  const cb = x * 0.18;
  const cr = y * 0.18;
  const rgb = [0.5 + 1.5748 * cr, 0.5 - 0.1873 * cb - 0.4681 * cr, 0.5 + 1.8556 * cb];
  return rgb.map((v) => Math.round(clamp(v, 0, 1) * 255)) as [number, number, number];
}

export function wheelGradient(): string {
  const stops: string[] = [];
  for (let a = 0; a <= 360; a += 30) {
    // CSS conic angles run clockwise from the top; the puck's from the right, counter-clockwise.
    const t = ((90 - a) * Math.PI) / 180;
    const [r, g, b] = wheelColor(Math.cos(t), Math.sin(t));
    stops.push(`rgb(${r} ${g} ${b}) ${a}deg`);
  }
  return `conic-gradient(${stops.join(", ")})`;
}

/** Points keep 1 unit apart and inside 1–99, so the fixed ends stay ends. */
const GAP = 1;

export function addPoint(list: Point[], p: Point): { points: Point[]; index: number } {
  const x = clamp(Math.round(p[0]), GAP, 100 - GAP);
  const y = clamp(Math.round(p[1]), 0, 100);
  if (list.some(([px]) => Math.abs(px - x) < GAP)) {
    const index = list.findIndex(([px]) => Math.abs(px - x) < GAP);
    return { points: movePoint(list, index, [x, y]), index };
  }
  const next = [...list, [x, y] as Point].sort((a, b) => a[0] - b[0]);
  return { points: next, index: next.findIndex(([px]) => px === x) };
}

/** Move a point, kept between its neighbours so the curve never folds back. */
export function movePoint(list: Point[], index: number, p: Point): Point[] {
  if (index < 0 || index >= list.length) return list;
  const lo = (list[index - 1]?.[0] ?? 0) + GAP;
  const hi = (list[index + 1]?.[0] ?? 100) - GAP;
  const next = list.slice();
  next[index] = [clamp(Math.round(p[0]), lo, hi), clamp(Math.round(p[1]), 0, 100)];
  return next;
}

export function removePoint(list: Point[], index: number): Point[] {
  return list.filter((_, i) => i !== index);
}

export function nearestPoint(list: Point[], p: Point, reach: number): number {
  let best = -1;
  let bestD = reach;
  list.forEach(([x, y], i) => {
    const d = Math.hypot(x - p[0], y - p[1]);
    if (d <= bestD) {
      best = i;
      bestD = d;
    }
  });
  return best;
}

export function nudgePoint(list: Point[], index: number, key: string, big: boolean): Point[] | null {
  const p = list[index];
  if (!p) return null;
  const s = big ? 10 : 1;
  const d = ({ ArrowUp: [0, s], ArrowDown: [0, -s], ArrowLeft: [-s, 0], ArrowRight: [s, 0] } as Record<string, [number, number]>)[key];
  return d ? movePoint(list, index, [p[0] + d[0], p[1] + d[1]]) : null;
}

/** Where a new point goes from the keyboard: the middle of the widest stretch, on the curve's line there. */
export function pointToAdd(list: Point[]): Point {
  const all: Point[] = [[0, 0], ...list, [100, 100]];
  let best = 0;
  for (let i = 1; i < all.length - 1; i++) if (all[i + 1]![0] - all[i]![0] > all[best + 1]![0] - all[best]![0]) best = i;
  const [a, b] = [all[best]!, all[best + 1]!];
  return [Math.round((a[0] + b[0]) / 2), Math.round((a[1] + b[1]) / 2)];
}

/**
 * The curve through the ends and the points as an SVG path in a 100 × 100
 * box (y drawn downward): a monotone cubic, so it never overshoots the
 * points the way a loose spline would.
 */
export function curvePath(list: Point[]): string {
  const p: Point[] = [[0, 0], ...list, [100, 100]];
  const n = p.length;
  const d: number[] = [];
  for (let i = 0; i < n - 1; i++) d.push((p[i + 1]![1] - p[i]![1]) / (p[i + 1]![0] - p[i]![0] || 1));
  const m: number[] = [d[0]!];
  for (let i = 1; i < n - 1; i++) m.push(d[i - 1]! * d[i]! <= 0 ? 0 : (d[i - 1]! + d[i]!) / 2);
  m.push(d[n - 2]!);
  for (let i = 0; i < n - 1; i++) {
    if (d[i] === 0) {
      m[i] = 0;
      m[i + 1] = 0;
      continue;
    }
    const a = m[i]! / d[i]!;
    const b = m[i + 1]! / d[i]!;
    const s = a * a + b * b;
    if (s > 9) {
      const t = 3 / Math.sqrt(s);
      m[i] = t * a * d[i]!;
      m[i + 1] = t * b * d[i]!;
    }
  }
  const f = (v: number) => Number(v.toFixed(2));
  let path = `M0 100`;
  for (let i = 0; i < n - 1; i++) {
    const h = (p[i + 1]![0] - p[i]![0]) / 3;
    path += ` C${f(p[i]![0] + h)} ${f(100 - (p[i]![1] + m[i]! * h))} ${f(p[i + 1]![0] - h)} ${f(100 - (p[i + 1]![1] - m[i + 1]! * h))} ${f(p[i + 1]![0])} ${f(100 - p[i + 1]![1])}`;
  }
  return path;
}

/** The sample each swatch shows: sky, skin, foliage and shadow, as sRGB 0–255. */
const SAMPLE: [number, number, number][] = [
  [124, 156, 196],
  [200, 150, 122],
  [104, 136, 92],
  [46, 48, 54],
];

/** A rough stand-in for each look; the preview and the export show the real thing. */
function lookColor([r, g, b]: [number, number, number], look: Look): [number, number, number] {
  const k = {
    none: { con: 1, sat: 1, warm: 0, lift: 0, split: 0 },
    natural: { con: 1.06, sat: 1.06, warm: 0.02, lift: 0, split: 0 },
    warm: { con: 1.02, sat: 1.06, warm: 0.12, lift: 0, split: 0 },
    cool: { con: 1.02, sat: 0.98, warm: -0.12, lift: 0, split: 0 },
    punchy: { con: 1.22, sat: 1.32, warm: 0.02, lift: 0, split: 0 },
    muted: { con: 0.9, sat: 0.55, warm: 0, lift: 10, split: 0 },
    film: { con: 0.94, sat: 0.84, warm: 0.04, lift: 18, split: 0.08 },
  }[look];
  const y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  let c = [r, g, b].map((v) => y + (v - y) * k.sat);
  c = c.map((v) => 128 + (v - 128) * k.con);
  c = [c[0]! * (1 + k.warm), c[1]! * (1 + k.warm * 0.25), c[2]! * (1 - k.warm)];
  // Film: teal in the shadows, warm in the highlights.
  const t = y / 255;
  c = [c[0]! * (1 + k.split * (t - 0.5)), c[1]!, c[2]! * (1 - k.split * (t - 0.5))];
  c = c.map((v) => k.lift + v * (1 - k.lift / 255));
  return c.map((v) => Math.round(clamp(v, 0, 255))) as [number, number, number];
}

export function lookChips(look: Look): string[] {
  return SAMPLE.map((s) => {
    const [r, g, b] = lookColor(s, look);
    return `rgb(${r} ${g} ${b})`;
  });
}
