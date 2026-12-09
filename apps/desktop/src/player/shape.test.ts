// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import type { Status } from "../engine";
import { cropPosition, shapeOfFootage } from "./shape";

function status(clips: { id: string; kind?: "video" | "audio" | "image"; size?: string | null }[], order: string[]): Status {
  return {
    project: "p",
    name: "p",
    clips: clips.map((c) => ({
      id: c.id,
      file: `${c.id}.mp4`,
      path: `${c.id}.mp4`,
      outside_folder: false,
      kind: c.kind ?? "video",
      duration: 10,
      size: c.size,
      in_edit: true,
      transcribed: false,
      warnings: [],
    })),
    edit: { planned_duration: 10, segments: 1, applied_proposals: [], captions: { enabled: true, style: "bold", max_words: 4 }, clip_order: order },
    pending_proposals: 0,
    stills_allowed: true,
  };
}

describe("the shape the footage asks for", () => {
  it("is 9:16 when the main video starts with a portrait clip", () => {
    expect(shapeOfFootage(status([{ id: "m1", size: "1080x1920" }], ["m1"]))).toBe("9x16");
  });
  it("is 16:9 for landscape or square footage", () => {
    expect(shapeOfFootage(status([{ id: "m1", size: "1920x1080" }], ["m1"]))).toBe("16x9");
    expect(shapeOfFootage(status([{ id: "m1", size: "1080x1080" }], ["m1"]))).toBe("16x9");
  });
  it("follows the main video's first clip, not the first clip added", () => {
    const s = status([{ id: "m1", size: "1920x1080" }, { id: "m2", size: "2160x3840" }], ["m2", "m1"]);
    expect(shapeOfFootage(s)).toBe("9x16");
  });
  it("is 16:9 with nothing to go by", () => {
    expect(shapeOfFootage(null)).toBe("16x9");
    expect(shapeOfFootage(status([], []))).toBe("16x9");
    expect(shapeOfFootage(status([{ id: "m1", size: null }], ["m1"]))).toBe("16x9");
  });
});

describe("where a filled frame is cropped", () => {
  // A 16:9 picture filling a 9:16 frame: scaled to the frame's height, so
  // 1920 × 1080 becomes about 3413 × 1920 and 2333 px of width are cut.
  const wide = { w: 1920, h: 1080 };
  const tall = { w: 1080, h: 1920 };

  it("centres across on the face, as the export does", () => {
    const p = cropPosition(wide, tall, { x: 0.3, y: 0.5 });
    // Offset = 3413 × 0.3 − 540 = 484, out of 2333 that can move.
    expect(p.x).toBeCloseTo((3413.33 * 0.3 - 540) / 2333.33 * 100, 1);
    expect(p.y).toBe(50);
  });
  it("never crops past the picture's edge", () => {
    expect(cropPosition(wide, tall, { x: 0.02, y: 0.5 }).x).toBe(0);
    expect(cropPosition(wide, tall, { x: 0.98, y: 0.5 }).x).toBe(100);
  });
  it("puts the face 40% down when the picture is cut top and bottom", () => {
    // A 9:16 picture filling a 16:9 frame: 1920 wide, 3413 tall, 2333 cut.
    const p = cropPosition(tall, wide, { x: 0.5, y: 0.3 });
    expect(p.x).toBe(50);
    expect(p.y).toBeCloseTo((3413.33 * 0.3 - 1080 * 0.4) / 2333.33 * 100, 1);
  });
  it("keeps the middle without a face", () => {
    expect(cropPosition(wide, tall, null)).toEqual({ x: 50, y: 50 });
  });
});
