// SPDX-License-Identifier: AGPL-3.0-only
// 16:9 fits the whole picture (black bars beside a portrait clip); the others
// fill the frame, cropped on the speaker's face as the engine crops it
// (render.rs `face_crop`). Until the person picks one, it follows the footage.

import type { Status, Target } from "../engine";
import { useApp, type AppState } from "../state/store";

/** `detail`: where it's posted. */
export const SHAPES: { id: Target; label: string; detail: string; w: number; h: number; fill: boolean }[] = [
  { id: "16x9", label: "16:9", detail: "YouTube, websites", w: 16, h: 9, fill: false },
  { id: "9x16", label: "9:16", detail: "Shorts, Reels, TikTok", w: 9, h: 16, fill: true },
  { id: "1x1", label: "1:1", detail: "LinkedIn, X", w: 1, h: 1, fill: true },
  { id: "4x5", label: "4:5", detail: "Instagram feed", w: 4, h: 5, fill: true },
];

const find = (shape: Target) => SHAPES.find((s) => s.id === shape) ?? SHAPES[0]!;
export const shapeLabel = (shape: Target) => find(shape).label;
/** Null when it fits the whole picture. */
export const fillOf = (shape: Target): { w: number; h: number } | null => {
  const s = find(shape);
  return s.fill ? { w: s.w, h: s.h } : null;
};

export function shapeOfFootage(status: Status | null): Target {
  const first = status?.edit.clip_order
    .map((id) => status.clips.find((c) => c.id === id))
    .find((c) => c?.kind === "video" && c.size);
  const [w, h] = (first?.size ?? "").split("x").map(Number);
  return w !== undefined && h !== undefined && w > 0 && h > w ? "9x16" : "16x9";
}

export const shapeIn = (s: Pick<AppState, "previewShape" | "status">): Target => s.previewShape ?? shapeOfFootage(s.status);
export const usePreviewShape = (): Target => useApp(shapeIn);

/**
 * Where a picture filling a frame is cropped, as `object-position`
 * percentages: centred across on the face (fractions of the picture), its
 * centre 40% of the way down, never past the picture's edge. Without a face,
 * the middle.
 */
export function cropPosition(
  picture: { w: number; h: number },
  frame: { w: number; h: number },
  face: { x: number; y: number } | null,
): { x: number; y: number } {
  if (!face) return { x: 50, y: 50 };
  const k = Math.max(frame.w / picture.w, frame.h / picture.h);
  const along = (size: number, out: number, at: number, share: number) => {
    const room = size * k - out;
    if (room <= 0.5) return 50;
    const offset = Math.min(Math.max(size * k * at - out * share, 0), room);
    return (offset / room) * 100;
  };
  return { x: along(picture.w, frame.w, face.x, 0.5), y: along(picture.h, frame.h, face.y, 0.4) };
}
