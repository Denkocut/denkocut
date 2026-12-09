// SPDX-License-Identifier: AGPL-3.0-only
// A graded clip is drawn through the same LUT the export uses (the engine's
// `lut` command), by a WebGL2 canvas (grade-gl.ts) right after its element.
// The canvas copies the element's inline style every tick, so the player
// engine and clipTransforms.ts keep working unchanged, and the element itself
// is hidden (`data-graded`) while it still plays and sounds. A dissolve between
// two graded pieces therefore blends two canvases exactly as it blends two
// <video>s. Ungraded clips keep the plain element and cost nothing.
//
// Face or background exposure: only a piece of the main video with a face
// found draws through the two face LUTs; others keep the plain LUT, as the
// export does.

import { z } from "zod";
import { run } from "../engine";
import type { TimelineV2 } from "../engine/timeline";
import { fileSrc } from "../lib/bridge";
import { subscribeGradeDraft, type GradeDraft } from "../state/gradeDraft";
import { playback } from "../state/playback";
import { parseCube, type Cube } from "./cube";
import { basicOf, correction, NEUTRAL, type Basic } from "./draft";
import { GradeRenderer, NO_SPATIAL, type FaceBox, type Spatial } from "./grade-gl";

type Segment = TimelineV2["segments"][number];
type Grade = Record<string, unknown>;

/** Read loosely: a missing or odd `spatial` means none. */
const LutResult = z.object({
  path: z.string(),
  spatial: z
    .object({
      vignette: z.object({ amount: z.number(), feather: z.number(), roundness: z.number() }).nullish(),
      sharpen: z.number().nullish(),
      grain: z.number().nullish(),
    })
    .nullish()
    .catch(null),
  face: z.object({ background: z.string(), face: z.string() }).nullish().catch(null),
});

/** The spatial effects as the export draws them (engine: lut.rs `vignette_at`, `sharpen_amount`, `grain_strength`). */
export function spatialOf(s: z.infer<typeof LutResult>["spatial"]): Spatial {
  const sharpen = Math.min(Math.max(s?.sharpen ?? 0, 0), 100);
  const grain = Math.min(Math.max(s?.grain ?? 0, 0), 100);
  const v = s?.vignette;
  return { vignette: v && v.amount > 0 ? { amount: v.amount, feather: v.feather, roundness: v.roundness } : null, sharpen: (sharpen / 100) * 1.5, grain: grain > 0 ? Math.max(1, Math.round(grain * 0.3)) : 0 };
}

// LUTs by grade: the same grade is the same file.
type LoadedCube = { path: string; cube: Cube };
type Lut = { state: "loading" } | { state: "failed" } | { state: "ready"; path: string; cube: Cube; spatial: Spatial; basic: Basic; face: { background: LoadedCube; face: LoadedCube } | null };
const luts = new Map<string, Lut>();
let queue: Promise<void> = Promise.resolve();

let project = "";
let segments: Segment[] = [];
let segGrades: ({ key: string; grade: Grade; basic: Basic } | null)[] = [];
let itemGrades = new Map<string, { key: string; grade: Grade; basic: Basic }>();
let draft: GradeDraft | null = null;
/** Worked out once per change rather than per frame. */
let draftKey = "";
/** The draft just let go of, shown until the change it made arrives (or HOLD_MS pass). */
const HOLD_MS = 3000;
let held: { draft: GradeDraft; until: number } | null = null;

interface Skin {
  canvas: HTMLCanvasElement;
  renderer: GradeRenderer;
  on: boolean;
  /** The LUT drawn (its grade key) and the grade wanted, to redo the correction only when they change. */
  lutKey: string | null;
  /** What the element showed when that LUT was chosen ("piece:3", "item:p2"): the LUT is kept for it while a new one loads. */
  lutFor: string;
  wantKey: string;
  dirty: boolean;
  stop: () => void;
}
let mainEls: HTMLVideoElement[] = [];
let itemEls: Map<string, HTMLMediaElement | HTMLImageElement> | null = null;
const skins = new Map<HTMLElement, Skin>();
/** Elements whose canvas couldn't start (no WebGL2): they stay plain. */
const failed = new WeakSet<HTMLElement>();
/** At most this many canvases (browsers cap WebGL contexts at about 16). */
const MAX_SKINS = 8;
const scratch = new Float32Array(5);

function gradeOf(grade: unknown, graded: unknown): { key: string; grade: Grade; basic: Basic } | null {
  if (graded === false || !grade || typeof grade !== "object") return null;
  const g = grade as Grade;
  return { key: JSON.stringify(g), grade: g, basic: basicOf(g) };
}

async function loadCube(path: string): Promise<Cube> {
  const url = fileSrc(path);
  if (!url) throw new Error("No way to read the LUT here.");
  const response = await fetch(url);
  if (!response.ok) throw new Error(`The LUT didn't load (${response.status}).`);
  return parseCube(await response.text());
}

function requestLut(key: string, basic: Basic, args: { at: number } | { item: string }): void {
  if (luts.has(key) || !project) return;
  luts.set(key, { state: "loading" });
  const forProject = project;
  // One at a time: the engine shouldn't be asked for a dozen LUTs at once.
  queue = queue.then(async () => {
    try {
      const result = LutResult.parse(await run("lut", { project: forProject, ...args }));
      const cube = await loadCube(result.path);
      const face = result.face ? { background: { path: result.face.background, cube: await loadCube(result.face.background) }, face: { path: result.face.face, cube: await loadCube(result.face.face) } } : null;
      luts.set(key, { state: "ready", path: result.path, cube, spatial: spatialOf(result.spatial), basic, face });
    } catch (error) {
      // The preview keeps its approximation; the export is unaffected.
      luts.set(key, { state: "failed" });
      console.warn("The colour preview couldn't load a LUT.", error);
    }
    for (const skin of skins.values()) skin.dirty = true;
    apply(playback.time);
  });
}

function draftFor(i: number, id: string | null): GradeDraft | null {
  const d = draft ?? (held && performance.now() < held.until ? held.draft : null);
  if (!d) return null;
  const s = id === null ? segments[i] : undefined;
  const mine = d.targets.some((t) => ("item" in t ? t.item === id : s !== undefined && t.at >= s.out_start && t.at < s.out_end));
  return mine ? d : null;
}

/** `id`: a placed item's id; null for the main video. */
function wanted(el: HTMLElement, id: string | null): { key: string; basic: Basic; lutKey: string | null } | null {
  let committed: { key: string; grade: Grade; basic: Basic } | null;
  let i = -1;
  if (id === null) {
    i = el.dataset.piece !== undefined ? Number(el.dataset.piece) : -1;
    const s = segments[i];
    if (!s || s.kind === "gap") return null;
    committed = segGrades[i] ?? null;
    if (committed) requestLut(committed.key, committed.basic, { at: (s.out_start + s.out_end) / 2 });
  } else {
    committed = itemGrades.get(id) ?? null;
    if (committed) requestLut(committed.key, committed.basic, { item: id });
  }
  const d = draftFor(i, id);
  // The draft holds only what's changing, laid over the clip's grade.
  if (d) return { key: `${committed?.key ?? ""}+${draftKey}`, basic: basicOf({ ...committed?.grade, ...d.values }), lutKey: lutReady(committed?.key) };
  return committed ? { key: committed.key, basic: committed.basic, lutKey: lutReady(committed.key) } : null;
}

const lutReady = (key: string | null | undefined) => (key && luts.get(key)?.state === "ready" ? key : null);

function makeSkin(el: HTMLVideoElement | HTMLImageElement): Skin | null {
  if (failed.has(el) || skins.size >= MAX_SKINS) return null;
  const canvas = document.createElement("canvas");
  canvas.className = `${el.className} pv-grade`;
  canvas.setAttribute("aria-hidden", "true");
  let renderer: GradeRenderer;
  try {
    renderer = new GradeRenderer(canvas);
  } catch (error) {
    failed.add(el);
    console.warn("The colour preview needs WebGL2; this clip plays ungraded.", error);
    return null;
  }
  el.after(canvas);
  // While playing, every tick draws (playback clock). While paused, a seek's
  // frame or a picture arrives after the tick that asked for it: draw then.
  // (requestVideoFrameCallback would save an upload per display frame, but
  // it isn't called for a hidden <video>.)
  const events = el instanceof HTMLVideoElement ? ["seeked", "loadeddata"] : ["load"];
  const arrived = () => {
    skin.dirty = true;
    if (!playback.playing) draw(el, skin);
  };
  for (const e of events) el.addEventListener(e, arrived);
  const skin: Skin = { canvas, renderer, on: false, lutKey: null, lutFor: "", wantKey: "", dirty: true, stop: () => events.forEach((e) => el.removeEventListener(e, arrived)) };
  skins.set(el, skin);
  return skin;
}

const MIRRORED = ["opacity", "zIndex", "translate", "transform", "clipPath", "filter", "mixBlendMode", "maskImage", "objectPosition"] as const;

function mirror(el: HTMLElement, canvas: HTMLCanvasElement): void {
  for (const prop of MIRRORED) {
    const v = el.style[prop];
    if (canvas.style[prop] !== v) canvas.style[prop] = v;
  }
  const webkitMask = el.style.getPropertyValue("-webkit-mask-image");
  if (canvas.style.getPropertyValue("-webkit-mask-image") !== webkitMask) canvas.style.setProperty("-webkit-mask-image", webkitMask);
}

function draw(el: HTMLVideoElement | HTMLImageElement, skin: Skin): void {
  if (!skin.on || !skin.dirty) return;
  try {
    if (skin.renderer.draw(el, playback.time)) skin.dirty = false;
  } catch (error) {
    // WebGL refused the picture (a file from another origin without CORS): this clip plays plain.
    console.warn("The colour preview couldn't read this clip's picture; it plays ungraded.", error);
    failed.add(el);
    setOn(el, skin, false);
    drop(el, skin);
  }
}

function drop(el: HTMLElement, skin: Skin): void {
  skin.stop();
  skin.renderer.dispose();
  skin.canvas.remove();
  skins.delete(el);
}

function setOn(el: HTMLElement, skin: Skin, on: boolean): void {
  if (skin.on === on) return;
  skin.on = on;
  skin.canvas.hidden = !on;
  if (on) el.dataset.graded = "";
  else delete el.dataset.graded;
  skin.dirty = true;
}

function update(el: HTMLVideoElement | HTMLImageElement, id: string | null): void {
  const want = wanted(el, id);
  let skin = skins.get(el);
  if (!want || failed.has(el)) {
    if (skin) setOn(el, skin, false);
    return;
  }
  skin ??= makeSkin(el) ?? undefined;
  if (!skin) return;
  // A changed grade whose LUT is still loading: keep this clip's last LUT, corrected towards the new values.
  const showing = id === null ? `piece:${el.dataset.piece}` : `item:${id}`;
  const lutKey = want.lutKey ?? (skin.lutFor === showing ? lutReady(skin.lutKey) : null);
  const lut = lutKey ? luts.get(lutKey) : undefined;
  const ready = lut?.state === "ready" ? lut : null;
  // Around the face and on it, for a piece of the main video with a face found.
  const box: FaceBox | null = id === null ? (segments[Number(el.dataset.piece)]?.face ?? null) : null;
  const split = ready?.face && box ? ready.face : null;
  // setFace first: the element may now show another piece with the same grade but its own face.
  if (skin.renderer.setFace(split?.face ?? null, box) || lutKey !== skin.lutKey || want.key !== skin.wantKey) {
    const base = split?.background ?? ready;
    skin.renderer.setLut(base?.path ?? null, base?.cube ?? null);
    skin.renderer.setSpatial(ready?.spatial ?? NO_SPATIAL);
    skin.renderer.setDraft(correction(ready?.basic ?? NEUTRAL, want.basic, scratch) ? scratch : null);
    skin.lutKey = lutKey;
    skin.wantKey = want.key;
    skin.dirty = true;
  }
  skin.lutFor = showing;
  setOn(el, skin, true);
  mirror(el, skin.canvas);
  // Playing: a new frame (or new grain) every tick. A still picture only redraws for grain.
  if (playback.playing && (el instanceof HTMLVideoElement || skin.renderer.animated)) skin.dirty = true;
  // Nothing to draw yet, or nothing seen: the other element waiting at the next piece is at opacity 0.
  // Mid-seek, uploading the frame can stall; `seeked` draws the new one.
  if ((el instanceof HTMLImageElement && !el.complete) || (el instanceof HTMLVideoElement && el.seeking) || el.style.opacity === "0") return;
  draw(el, skin);
}

function apply(_t: number): void {
  // A placed picture's element goes when it's deleted or the playhead moves far from it; its canvas and WebGL context go too.
  for (const [el, skin] of skins) {
    if (!el.isConnected) drop(el, skin);
  }
  for (const el of mainEls) update(el, null);
  for (const [id, el] of itemEls ?? []) {
    if (el instanceof HTMLVideoElement || el instanceof HTMLImageElement) update(el, id);
  }
}

/** Call after the engine and the looks have subscribed, so this tick copies their styles. */
export function attachGrades(main: HTMLVideoElement[], items: Map<string, HTMLMediaElement | HTMLImageElement>): () => void {
  mainEls = main;
  itemEls = items;
  const stop = playback.subscribe(apply);
  const stopDraft = subscribeGradeDraft(showDraft);
  apply(playback.time);
  return () => {
    stop();
    stopDraft();
    for (const [el, skin] of skins) {
      skin.stop();
      skin.renderer.dispose();
      skin.canvas.remove();
      delete el.dataset.graded;
    }
    skins.clear();
    mainEls = [];
    itemEls = null;
  };
}

export function showGrades(tl: TimelineV2 | null, projectPath: string): void {
  if (projectPath !== project) luts.clear();
  project = projectPath;
  segments = tl?.segments ?? [];
  segGrades = segments.map((s) => gradeOf(s.grade, s.graded));
  itemGrades = new Map();
  for (const track of tl?.tracks ?? []) {
    for (const item of track.items) {
      const g = gradeOf(item.grade, item.graded);
      if (g) itemGrades.set(item.id, g);
    }
  }
  // The change a let-go draft made has arrived.
  held = null;
  // A placed clip taken off the timeline takes its canvas with it.
  for (const [el, skin] of skins) {
    if (el.isConnected) {
      skin.dirty = true;
      continue;
    }
    skin.stop();
    skin.renderer.dispose();
    skin.canvas.remove();
    skins.delete(el);
  }
  // Ask for every graded clip's LUT now, so none waits when playback reaches it.
  segGrades.forEach((g, i) => g && requestLut(g.key, g.basic, { at: (segments[i]!.out_start + segments[i]!.out_end) / 2 }));
  for (const [id, g] of itemGrades) requestLut(g.key, g.basic, { item: id });
  apply(playback.time);
}

function showDraft(next: GradeDraft | null): void {
  if (!next && draft) {
    held = { draft, until: performance.now() + HOLD_MS };
    // If no change arrives (the drag was abandoned), go back to the clip's grade.
    setTimeout(() => apply(playback.time), HOLD_MS + 20);
  }
  draft = next;
  if (next) draftKey = JSON.stringify(next.values);
  apply(playback.time);
}

/** Dev only: the active canvas's pixels for the main video, for the preview-against-export check. */
export function readGradedFrame(): { width: number; height: number; pixels: Uint8Array } | null {
  for (const el of mainEls) {
    const skin = skins.get(el);
    if (!skin?.on || el.style.opacity !== "1") continue;
    skin.dirty = true;
    draw(el, skin);
    return { width: skin.canvas.width, height: skin.canvas.height, pixels: skin.renderer.readPixels() };
  }
  return null;
}
