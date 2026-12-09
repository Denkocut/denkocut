// SPDX-License-Identifier: AGPL-3.0-only
// Gestures write styles straight to the clip while the pointer moves and run
// one engine command on release.

import type { PointerEvent as ReactPointerEvent } from "react";
import type { Target } from "../engine/timeline";
import { slipClip, splitAt, trimClip } from "../state/edits";
import { movePlayhead, playheadNow } from "../state/playback";
import { useApp } from "../state/store";
import { beginGesture } from "./drag";
import { snapPoints, snapTime } from "./geometry";

export interface ClipInfo {
  outStart: number;
  outEnd: number;
  speed: number;
  pps: number;
  locked: boolean;
  still: boolean;
  /** Placed item id (absent for a piece of the main video). */
  item?: string;
  target: Target;
  select: () => void;
  /** Start dragging the clip to move it; `onClick` runs if it's only clicked. */
  startMove: (e: ReactPointerEvent<HTMLElement>, onClick: () => void) => void;
}

/** Edge zone for trimming, in pixels from each end of a clip. */
const EDGE = 6;

/**
 * A click that doesn't drag also moves the playhead to where you clicked. A
 * locked clip can only be selected (and the playhead still moves).
 */
export function onClipDown(e: ReactPointerEvent<HTMLElement>, c: ClipInfo) {
  if (e.button !== 0) return;
  e.stopPropagation();
  const { tool, snap, timeline } = useApp.getState();
  const el = e.currentTarget;
  const rect = el.getBoundingClientRect();
  const x = e.clientX - rect.left;
  const at = timeline ? snapTime(c.outStart + x / c.pps, snapPoints(timeline, -1), c.pps, snap) : c.outStart;
  const seek = () => movePlayhead(at);
  if (tool === "cut") {
    c.select();
    if (c.locked || !timeline) return;
    seek();
    void splitAt(at, c.item);
    return;
  }
  if (c.locked) {
    c.select();
    seek();
    return;
  }
  const edge = rect.width >= EDGE * 3 ? (x <= EDGE ? "start" : rect.width - x <= EDGE ? "end" : null) : null;
  if (edge && (tool === "select" || tool === "ripple")) {
    c.select();
    trimGesture(e, el, c, edge, tool === "ripple", seek);
    return;
  }
  if (tool === "slip") {
    c.select();
    if (c.still) seek();
    else slipGesture(e, el, c, seek);
    return;
  }
  c.startMove(e, seek);
}

function trimGesture(e: ReactPointerEvent<HTMLElement>, el: HTMLElement, c: ClipInfo, edge: "start" | "end", ripple: boolean, onClick: () => void) {
  const { timeline, snap } = useApp.getState();
  const points = timeline ? snapPoints(timeline, playheadNow(), c.item) : [];
  const fps = timeline?.fps ?? 30;
  const left0 = el.style.left;
  const width0 = el.style.width;
  const leftPx = parseFloat(left0) || 0;
  const widthPx = parseFloat(width0) || el.offsetWidth;
  const orig = edge === "start" ? c.outStart : c.outEnd;
  let by = 0;
  const restore = () => {
    el.style.left = left0;
    el.style.width = width0;
  };
  beginGesture(e.nativeEvent, {
    cursor: "ew-resize",
    onClick,
    move(dx) {
      let t = snapTime(orig + dx / c.pps, points, c.pps, snap);
      t = edge === "start" ? Math.min(Math.max(0, t), c.outEnd - 0.1) : Math.max(t, c.outStart + 0.1);
      by = t - orig;
      const px = by * c.pps;
      if (edge === "start") {
        el.style.left = `${leftPx + px}px`;
        el.style.width = `${Math.max(1, widthPx - px)}px`;
      } else {
        el.style.width = `${Math.max(1, widthPx + px)}px`;
      }
      const sign = by >= 0 ? "+" : "−";
      return `${edge === "start" ? "Start" : "End"} ${sign}${Math.abs(by).toFixed(2)} s`;
    },
    end() {
      if (Math.abs(by) < 1 / fps) {
        restore();
        return;
      }
      // The clip is redrawn from the engine; if nothing changed, put it back.
      void trimClip(c.target, edge, by, ripple).finally(restore);
    },
    cancel: restore,
  });
}

/** Drag inside a clip with Slip: its footage slides under a fixed frame (drag left for later footage). */
function slipGesture(e: ReactPointerEvent<HTMLElement>, el: HTMLElement, c: ClipInfo, onClick: () => void) {
  const fps = useApp.getState().timeline?.fps ?? 30;
  const inner = el.querySelector<HTMLElement>(".wave, .item-name");
  let by = 0;
  const restore = () => {
    if (inner) inner.style.translate = "";
  };
  beginGesture(e.nativeEvent, {
    cursor: "col-resize",
    onClick,
    move(dx) {
      by = (-dx / c.pps) * c.speed;
      if (inner) inner.style.translate = `${dx}px 0`;
      return by >= 0 ? `Shows footage ${by.toFixed(2)} s later` : `Shows footage ${Math.abs(by).toFixed(2)} s earlier`;
    },
    end() {
      restore();
      if (Math.abs(by) >= 1 / fps) void slipClip(c.target, by);
    },
    cancel: restore,
  });
}
