// SPDX-License-Identifier: AGPL-3.0-only

import type { Target, TimelineV2 } from "../../engine/timeline";
import { baseName, seconds } from "../../lib/format";
import { clipsOnTrack, findItem, segmentOf } from "../../state/selection";
import type { Selection } from "../../state/store";
import { itemKey, pieceKey } from "../../player/clipTransforms";
import { fromEngine, type ClipTransform } from "../../player/transform";

type Segment = TimelineV2["segments"][number];
type Cut = TimelineV2["cuts"][number];

export const shortName = (file: string) => baseName(file).replace(/\.[^.]+$/, "");

export interface InspectedClip {
  key: string;
  target: Target;
  main: boolean;
  name: string;
  track: { id: string; name: string };
  start: number;
  end: number;
  /** Seconds of footage it plays: its length at normal speed. */
  footage: number;
  picture: boolean;
  timed: boolean;
  /** Overlays play their picture only. */
  sound: boolean;
  percent: number;
  ramp: { from: number; to: number } | null;
  reverse: boolean;
  smooth: boolean;
  keepPitch: boolean;
  look: ClipTransform;
  /** A placed sound's volume (dB), fades (seconds) and dip under speech. */
  mix: { db: number; fadeIn: number; fadeOut: number; dip: boolean } | null;
  locked: boolean;
  waiting: boolean;
  /** Read from what the timeline carries: older engines leave the fields out. */
  supports: { transform: boolean; speedExtras: boolean };
}

const pct = (speed: number) => Math.round(speed * 1000) / 10;

export function inspectedClip(tl: TimelineV2, sel: Selection | null): InspectedClip | null {
  if (sel?.kind === "piece") {
    const s = segmentOf(tl, sel);
    if (!s) return null;
    const track = tl.tracks.find((t) => t.id === "v1");
    const freeze = s.kind === "freeze";
    return {
      key: pieceKey(s),
      target: { at: (s.out_start + s.out_end) / 2 },
      main: true,
      name: shortName(s.file),
      track: { id: "v1", name: track?.name ?? "V1" },
      start: s.out_start,
      end: s.out_end,
      footage: freeze ? s.out_end - s.out_start : s.src_end - s.src_start,
      picture: true,
      timed: !freeze,
      sound: !freeze,
      percent: pct(s.speed),
      ramp: rampPercent(s.ramp),
      reverse: s.reverse ?? false,
      smooth: s.smooth ?? false,
      keepPitch: s.keep_pitch ?? true,
      look: fromEngine(s.transform, s.keyframes),
      mix: null,
      locked: tl.tracks.some((t) => (t.id === "v1" || t.id === "a1") && t.locked),
      waiting: false,
      supports: { transform: s.transform !== undefined, speedExtras: s.reverse !== undefined },
    };
  }
  if (sel?.kind === "placed") {
    const found = findItem(tl, sel.id);
    if (!found) return null;
    const { item, track } = found;
    return {
      key: itemKey(item.id),
      target: { item: item.id },
      main: false,
      name: shortName(item.file),
      track: { id: track.id, name: track.name },
      start: item.out_start,
      end: item.out_end,
      footage: item.media_kind === "image" ? item.out_end - item.out_start : (item.out_end - item.out_start) * item.speed,
      picture: item.media_kind !== "audio",
      timed: item.media_kind !== "image",
      sound: item.media_kind === "audio",
      percent: pct(item.speed),
      ramp: rampPercent(item.ramp),
      reverse: item.reverse ?? false,
      smooth: item.smooth ?? false,
      keepPitch: item.keep_pitch ?? true,
      look: fromEngine(item.transform, item.keyframes),
      mix: item.media_kind === "audio" ? { db: item.gain_db, fadeIn: item.fade_in, fadeOut: item.fade_out, dip: item.duck_db < 0 } : null,
      locked: track.locked,
      waiting: item.status === "proposed",
      supports: { transform: item.transform !== undefined, speedExtras: item.reverse !== undefined },
    };
  }
  return null;
}

export function trackClips(tl: TimelineV2, id: string): InspectedClip[] {
  return clipsOnTrack(tl, id).flatMap((sel) => inspectedClip(tl, sel) ?? []);
}

export function shared<T>(values: readonly T[]): T | null {
  return values.length > 0 && values.every((v) => v === values[0]) ? values[0]! : null;
}

export function keyTime(clip: Pick<InspectedClip, "start" | "end">, playhead: number, fps: number): number {
  const last = Math.max(clip.start, clip.end - 1 / fps);
  return Math.min(Math.max(playhead, clip.start), last);
}

/** The engine plays a ramp as this many equal stretches of footage (piece.rs RAMP_STEPS). */
const RAMP_STEPS = 8;

/** A ramp as the engine plays it: equal stretches of footage, each at the next of evenly spaced speeds. */
export function playedLength(footage: number, percent: number, rampTo?: number | null): number {
  if (rampTo == null) return percent > 0 ? footage / (percent / 100) : footage;
  let time = 0;
  for (let k = 0; k < RAMP_STEPS; k++) {
    const v = (percent + ((rampTo - percent) * k) / (RAMP_STEPS - 1)) / 100;
    time += footage / RAMP_STEPS / v;
  }
  return time;
}

const rampPercent = (r: { from: number; to: number } | null | undefined) => (r ? { from: pct(r.from), to: pct(r.to) } : null);

export function lengthText(footage: number, length: number): string {
  return Math.abs(footage - length) < 0.05 ? seconds(length) : `${seconds(footage)} → ${seconds(length)}`;
}

/**
 * The cuts a transition or a J/L cut can go on: the engine's own rule
 * (main_edits.rs nearest_cut). Not a split, where the same footage carries on
 * (a freeze frame's edges count as that), and not beside a gap.
 */
export function realCuts(tl: TimelineV2): Cut[] {
  return tl.cuts
    .filter((c) => {
      if (c.continuous) return false;
      const a = tl.segments.find((s) => Math.abs(s.out_end - c.at) < 0.002);
      const b = tl.segments.find((s) => Math.abs(s.out_start - c.at) < 0.002);
      if (!a || !b || a.kind === "gap" || b.kind === "gap") return false;
      return !(a.media_id === b.media_id && Math.abs(a.src_end - b.src_start) < 0.002);
    })
    .sort((a, b) => a.at - b.at);
}

/** The earlier one on a tie, or -1 with none. */
export function nearestCut(cuts: Pick<Cut, "at">[], t: number): number {
  let best = -1;
  for (let i = 0; i < cuts.length; i++) {
    if (best < 0 || Math.abs(cuts[i]!.at - t) < Math.abs(cuts[best]!.at - t) - 1e-9) best = i;
  }
  return best;
}

export function cutSides(tl: TimelineV2, at: number): { before: string; after: string } {
  const name = (s: Segment | undefined) => (!s ? "the start" : s.kind === "gap" ? "a gap" : shortName(s.file));
  const before = tl.segments.find((s) => Math.abs(s.out_end - at) < 0.02);
  const after = tl.segments.find((s) => Math.abs(s.out_start - at) < 0.02);
  return { before: name(before), after: after ? name(after) : "the end" };
}

/** "dip" from older engines reads as a dip to black. */
export type TransitionKind = "none" | "dissolve" | "black" | "white" | "wipe" | "push";

export function transitionKind(cut: Pick<Cut, "transition">): TransitionKind {
  const k = cut.transition?.kind;
  if (!k) return "none";
  return k === "dip" ? "black" : k;
}
