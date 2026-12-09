// SPDX-License-Identifier: AGPL-3.0-only

import type { TimelineV2 } from "../engine/timeline";

/** The track headers' width and the gap before the lanes, in px: where time 0 sits. */
export const HEAD_W = 172;
export const GAP = 10;

const CLOSEST_PPS = 400;

export function maxZoom(span: number, viewport: number): number {
  return Math.max(8, Math.round((span * CLOSEST_PPS) / Math.max(1, viewport)));
}

function zoomLevels(max: number): number[] {
  const levels: number[] = [];
  for (let z = 1; z < max - 1e-6; z *= 2) {
    levels.push(z);
    if (z * 1.5 < max - 1e-6) levels.push(z * 1.5);
  }
  levels.push(max);
  return levels;
}

export function zoomStep(current: number, direction: 1 | -1, max = 8): number {
  const levels = zoomLevels(max);
  const at = levels.findIndex((z) => z >= current - 1e-6);
  const index = Math.min(levels.length - 1, Math.max(0, (at < 0 ? levels.length - 1 : at) + direction));
  return levels[index]!;
}

/** How close to the lanes' edge (px) a drag starts scrolling the timeline. */
const EDGE = 40;

/**
 * How fast to scroll the timeline while dragging at `x`, with the lanes
 * showing from `left` to `right`, in px per ms: 0 away from the edges,
 * negative near the left, positive near the right. It speeds up the
 * deeper the pointer goes, past the edge too, up to 3 px per ms.
 */
export function edgeScrollSpeed(x: number, left: number, right: number): number {
  const depth = x > right - EDGE ? x - (right - EDGE) : x < left + EDGE ? left + EDGE - x : 0;
  const speed = Math.min(3, depth * 0.02);
  return x < left + EDGE ? -speed : speed;
}

const STEPS = [0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1200];

export function ticks(duration: number, pxPerSec: number, from = 0, to = duration): number[] {
  const step = STEPS.find((s) => s * pxPerSec >= 72) ?? STEPS[STEPS.length - 1]!;
  const out: number[] = [];
  const last = Math.min(duration, to) + 1e-6;
  for (let k = Math.max(0, Math.ceil(from / step - 1e-6)); k * step <= last && out.length < 2000; k++) {
    out.push(Math.round(k * step * 1000) / 1000);
  }
  return out;
}

/** "1:05", "1:05.5" when the ruler is fine enough to need tenths, "1:59:58" past the first hour. */
export function rulerLabel(t: number): string {
  const h = Math.floor(t / 3600);
  const m = Math.floor((t - h * 3600) / 60);
  const s = t - h * 3600 - m * 60;
  const whole = Math.abs(s - Math.round(s)) < 1e-6;
  const sec = whole ? String(Math.round(s)).padStart(2, "0") : s.toFixed(1).padStart(4, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

/** Where the timeline ends: the main video's end, or later when something placed runs on past it (shown whole, to trim). */
export function timelineEnd(timeline: TimelineV2): number {
  let end = timeline.duration;
  for (const track of timeline.tracks) {
    for (const item of track.items) end = Math.max(end, item.out_end);
  }
  return end;
}

function edges(timeline: TimelineV2, skip?: string): number[] {
  const points = [0, timeline.duration];
  for (const s of timeline.segments) {
    points.push(s.out_start, s.out_end);
  }
  for (const track of timeline.tracks) {
    for (const item of track.items) {
      if (item.id !== skip) {
        points.push(item.out_start, item.out_end);
      }
    }
  }
  return points;
}

export function snapPoints(timeline: TimelineV2, playhead: number, skip?: string): number[] {
  return [...edges(timeline, skip), playhead];
}

/** Where Up and Down go: the edges above, to the millisecond, in order. */
export function editPoints(timeline: TimelineV2): number[] {
  return [...new Set(edges(timeline).map((p) => Math.round(p * 1000) / 1000))].sort((a, b) => a - b);
}

export function snapTime(t: number, points: number[], pxPerSec: number, enabled: boolean): number {
  if (!enabled || pxPerSec <= 0) {
    return t;
  }
  let best = t;
  let bestPx = 8;
  if (t * pxPerSec < 12) {
    return 0;
  }
  for (const p of points) {
    const px = Math.abs(p - t) * pxPerSec;
    if (px < bestPx) {
      best = p;
      bestPx = px;
    }
  }
  return best;
}

/** Where V1's clips start and end: the places a video dropped on V1 can join. */
export function sequenceBoundaries(timeline: TimelineV2): number[] {
  const bounds: number[] = [0];
  let last = "";
  for (const s of timeline.segments) {
    if (s.media_id !== last && s.out_start > 0) {
      bounds.push(s.out_start);
    }
    last = s.media_id;
  }
  bounds.push(timeline.duration);
  return [...new Set(bounds)];
}

export function nearest(t: number, options: number[]): number {
  return options.reduce((best, o) => (Math.abs(o - t) < Math.abs(best - t) ? o : best), options[0] ?? 0);
}

/** Where V1's pieces start and end (gaps and freeze frames too): the places footage can be inserted. */
export function pieceBoundaries(timeline: TimelineV2): number[] {
  return [...new Set([0, ...timeline.segments.map((s) => s.out_end)])];
}

/** At most one bar per pixel of `width`, each the loudest level it covers. */
export function waveBars(levels: readonly number[], width: number): number[] {
  const n = Math.max(1, Math.floor(width));
  if (levels.length <= n) return [...levels];
  const bars = new Array<number>(n).fill(0);
  for (let i = 0; i < levels.length; i++) {
    const b = Math.floor((i * n) / levels.length);
    if (levels[i]! > bars[b]!) bars[b] = levels[i]!;
  }
  return bars;
}
