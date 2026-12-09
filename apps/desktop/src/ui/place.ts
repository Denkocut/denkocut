// SPDX-License-Identifier: AGPL-3.0-only

export type Side = "bottom-start" | "bottom-end" | "top" | "right-start";

export interface Placement {
  x: number;
  y: number;
  origin: string;
}

const EDGE = 8;

export function place(anchor: DOMRect, popup: { width: number; height: number }, side: Side, gap = 6): Placement {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const clampX = (x: number) => Math.min(Math.max(EDGE, x), Math.max(EDGE, vw - popup.width - EDGE));
  const clampY = (y: number) => Math.min(Math.max(EDGE, y), Math.max(EDGE, vh - popup.height - EDGE));

  if (side === "right-start") {
    const fitsRight = anchor.right + gap + popup.width <= vw - EDGE;
    const x = fitsRight ? anchor.right + gap : anchor.left - gap - popup.width;
    return { x: clampX(x), y: clampY(anchor.top - 5), origin: fitsRight ? "top left" : "top right" };
  }

  if (side === "top") {
    const above = anchor.top - gap - popup.height;
    const flip = above < EDGE;
    const y = flip ? anchor.bottom + gap : above;
    return { x: clampX(anchor.left + anchor.width / 2 - popup.width / 2), y: clampY(y), origin: flip ? "top center" : "bottom center" };
  }

  const below = anchor.bottom + gap;
  const flip = below + popup.height > vh - EDGE && anchor.top - gap - popup.height >= EDGE;
  const y = flip ? anchor.top - gap - popup.height : below;
  const alignEnd = side === "bottom-end";
  const x = alignEnd ? anchor.right - popup.width : anchor.left;
  const vertical = flip ? "bottom" : "top";
  const horizontal = alignEnd ? "right" : "left";
  return { x: clampX(x), y: clampY(y), origin: `${vertical} ${horizontal}` };
}
