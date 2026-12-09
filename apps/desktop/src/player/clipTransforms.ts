// SPDX-License-Identifier: AGPL-3.0-only
// On every tick of the playback clock, outside React, writes each clip's
// transform as CSS (transform.ts). It writes only transform, clip-path,
// filter, mix-blend-mode and the fill crop (shape.ts); the player engine keeps
// opacity and stacking.

import type { TimelineV2 } from "../engine/timeline";
import { playback } from "../state/playback";
import { cropPosition } from "./shape";
import { fromEngine, IDENTITY, toCss, valuesAt, type Blend, type ClipTransform, type TransformValues } from "./transform";

type Segment = TimelineV2["segments"][number];

/** A piece by what it plays, a placed item by its id. */
export function pieceKey(s: Pick<Segment, "kind" | "media_id" | "src_start">): string {
  return `${s.kind}:${s.media_id}@${s.src_start}`;
}
export const itemKey = (id: string) => `item:${id}`;

let main: HTMLVideoElement[] = [];
let items: Map<string, HTMLMediaElement | HTMLImageElement> | null = null;
let segments: Segment[] = [];
let looks = new Map<string, ClipTransform>();
let preview: { key: string; values: Partial<TransformValues>; blend?: Blend } | null = null;
/** The frame's shape when it's filled (9:16, 1:1, 4:5), else null; and the clips a fill export frames on faces. */
let fillShape: { w: number; h: number } | null = null;
let reframed = new Set<string>();
/** What each element was last given, so an unchanged frame writes nothing. */
const written = new WeakMap<HTMLElement, string>();

function write(el: HTMLElement, key: string | null, t: number): void {
  const look = key ? looks.get(key) : undefined;
  const mine = preview && preview.key === key ? preview : null;
  let css = "|||";
  let parts = { transform: "", clipPath: "", filter: "", mixBlendMode: "" };
  if (look || mine) {
    parts = toCss({ ...valuesAt(look ?? IDENTITY, t), ...mine?.values }, mine?.blend ?? look?.blend ?? "normal");
    css = `${parts.transform}|${parts.clipPath}|${parts.filter}|${parts.mixBlendMode}`;
  }
  if ((written.get(el) ?? "|||") === css) return;
  written.set(el, css);
  el.style.transform = parts.transform;
  el.style.clipPath = parts.clipPath;
  el.style.filter = parts.filter;
  el.style.mixBlendMode = parts.mixBlendMode;
}

/**
 * Crop a piece filling the frame as the export does (render.rs `face_crop`):
 * on its face, or a little low of the middle in a clip framed on faces
 * elsewhere, or the middle.
 */
function crop(el: HTMLVideoElement, s: Segment | undefined): void {
  let at = "";
  if (fillShape && s && el.videoWidth && el.videoHeight) {
    const face = s.face ? { x: s.face.x + s.face.w / 2, y: s.face.y + s.face.h / 2 } : reframed.has(s.media_id) ? { x: 0.5, y: 0.5 } : null;
    const p = cropPosition({ w: el.videoWidth, h: el.videoHeight }, fillShape, face);
    at = `${p.x.toFixed(2)}% ${p.y.toFixed(2)}%`;
  }
  if (el.style.objectPosition !== at) el.style.objectPosition = at;
}

function apply(t: number): void {
  for (const el of main) {
    // The player engine notes which piece each main element holds.
    const s = el.dataset.piece !== undefined ? segments[Number(el.dataset.piece)] : undefined;
    write(el, s ? pieceKey(s) : null, t);
    crop(el, s);
  }
  for (const [id, el] of items ?? []) {
    if (!(el instanceof HTMLAudioElement)) write(el, itemKey(id), t);
  }
}

export function attachLooks(mainEls: HTMLVideoElement[], itemEls: Map<string, HTMLMediaElement | HTMLImageElement>): () => void {
  main = mainEls;
  items = itemEls;
  const stop = playback.subscribe((t) => apply(t));
  // A crop needs the picture's size, known once a file's start has loaded.
  const loaded = () => apply(playback.time);
  for (const el of mainEls) el.addEventListener("loadedmetadata", loaded);
  apply(playback.time);
  return () => {
    stop();
    for (const el of mainEls) el.removeEventListener("loadedmetadata", loaded);
    main = [];
    items = null;
  };
}

export function showLooks(tl: TimelineV2 | null, fill: { w: number; h: number } | null = null): void {
  segments = tl?.segments ?? [];
  fillShape = fill;
  reframed = new Set(segments.filter((s) => s.face).map((s) => s.media_id));
  looks = new Map();
  for (const s of segments) {
    if (s.transform || s.keyframes?.length) looks.set(pieceKey(s), fromEngine(s.transform, s.keyframes));
  }
  for (const track of tl?.tracks ?? []) {
    for (const i of track.items) {
      if (i.transform || i.keyframes?.length) looks.set(itemKey(i.id), fromEngine(i.transform, i.keyframes));
    }
  }
  apply(playback.time);
}

/** Before the engine has them (a slider mid-drag); null puts the clip back. */
export function previewLook(next: { key: string; values: Partial<TransformValues>; blend?: Blend } | null): void {
  preview = next;
  apply(playback.time);
}
