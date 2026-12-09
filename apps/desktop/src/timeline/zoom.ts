// SPDX-License-Identifier: AGPL-3.0-only
// The time under the anchor stays put; the timeline applies it when it
// redraws at the new zoom (Timeline.tsx).

import { useApp } from "../state/store";

let anchor: number | null = null;

/** Zoom to `next`, keeping the time `anchorX` px from the timeline's left edge in place (its middle when left out). */
export function setZoom(next: number, anchorX?: number): void {
  anchor = anchorX ?? null;
  useApp.setState((s) => ({ zoom: Math.min(Math.max(1, next), s.zoomMax) }));
}

/** The anchor for the zoom change being drawn, once. */
export function takeZoomAnchor(): number | null {
  const a = anchor;
  anchor = null;
  return a;
}
