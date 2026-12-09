// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import type { DragPayload } from "./drag";
import { dropTarget } from "./dropTarget";
import { pieces, placed, timeline, trackOf } from "./testTimeline";

const view = { pps: 100, playhead: 0, snap: true };
const video: DragPayload = { kind: "video", label: "take.mp4", length: 3, media: "m1" };
const audio: DragPayload = { kind: "audio", label: "music.wav", length: 30, media: "m2" };
const still: DragPayload = { kind: "image", label: "logo.png", length: 4, media: "m3" };

// A 6-second main video: clip a for 4 s, then clip b.
const edit = timeline({ segments: pieces(["a", 0, 4], ["b", 0, 2]), items: [placed("p1", "v2", 1, 2)] });

describe("dropTarget", () => {
  it("refuses a locked track", () => {
    const locked = timeline({ segments: pieces(["a", 0, 4]), lock: ["v2"] });
    expect(dropTarget(locked, { track: trackOf(locked, "v2") }, 1, video, view)).toMatchObject({ valid: false, reason: "V2 is locked", hint: "V2 is locked" });
  });

  it("slides sound dropped on a video track or on A1 to the nearest free audio track", () => {
    expect(dropTarget(edit, { track: trackOf(edit, "v2") }, 1, audio, view)).toMatchObject({ track: "a2", valid: true, hint: "A2 at 0:01.00" });
    expect(dropTarget(edit, { track: trackOf(edit, "a1") }, 1, audio, view)).toMatchObject({ track: "a2", valid: true, hint: "A2 at 0:01.00" });
  });

  it("slides a drop onto something already there to a free track, or to a new one", () => {
    const busy = timeline({ segments: pieces(["a", 0, 4], ["b", 0, 2]), items: [placed("p1", "v2", 1, 3), placed("p2", "a2", 0, 6, { media_kind: "audio" })] });
    expect(dropTarget(busy, { track: trackOf(busy, "a2") }, 1.5, audio, view)).toMatchObject({ track: "new", newKind: "audio", valid: true, hint: "a new audio track at 0:01.50" });
    expect(dropTarget(busy, { track: trackOf(busy, "v2") }, 1.5, still, view)).toMatchObject({ track: "new", newKind: "video", valid: true, hint: "a new video track at 0:01.50" });
    const a3 = { ...trackOf(busy, "a2"), id: "a3", name: "A3", label: "", items: [] };
    const more = { ...busy, tracks: [...busy.tracks, a3] };
    expect(dropTarget(more, { track: trackOf(more, "a2") }, 1.5, audio, view)).toMatchObject({ track: "a3", valid: true, hint: "A3 at 0:01.50" });
    expect(dropTarget(busy, { track: trackOf(busy, "v2") }, 3.5, still, view)).toMatchObject({ track: "v2", valid: true });
  });

  it("places music on A2, snapped to a nearby edge", () => {
    expect(dropTarget(edit, { track: trackOf(edit, "a2") }, 2.05, audio, view)).toMatchObject({ track: "a2", time: 2, valid: true, hint: "A2 at 0:02.00" });
  });

  it("makes the first video the main video, whichever video track it's dropped on", () => {
    const empty = timeline();
    expect(dropTarget(empty, { track: trackOf(empty, "v2") }, 3, video, view)).toMatchObject({ valid: true, hint: "Becomes the main video (V1)" });
    expect(dropTarget(empty, { newTrack: "video" }, 3, video, view)).toMatchObject({ valid: true, hint: "Becomes the main video (V1)" });
  });

  it("asks for a main video before anything else goes on an empty timeline", () => {
    const empty = timeline();
    expect(dropTarget(empty, { track: trackOf(empty, "v2") }, 0, still, view)).toMatchObject({ valid: false, reason: "Put a video on V1 first: everything else is timed against it" });
    const v1Locked = timeline({ lock: ["v1"] });
    expect(dropTarget(v1Locked, { track: trackOf(v1Locked, "v2") }, 0, video, view)).toMatchObject({ valid: false, reason: "V1 is locked" });
  });

  it("moves a main-video piece only to a join between V1's clips", () => {
    const piece: DragPayload = { ...video, media: "a", piece: { from: 0, length: 4 } };
    expect(dropTarget(edit, { track: trackOf(edit, "v1") }, 4.6, piece, view)).toMatchObject({ track: "v1", time: 4, valid: true, hint: "Move the clip to 0:04.00" });
    expect(dropTarget(edit, { track: trackOf(edit, "v1") }, 4.6, piece, view)).toMatchObject({ insert: false });
  });

  it("inserts a clip from Media between any two pieces of the main video", () => {
    const split = timeline({ segments: pieces(["a", 0, 2], ["a", 3, 5], ["b", 0, 2]) });
    expect(dropTarget(split, { track: trackOf(split, "v1") }, 2.2, video, view)).toMatchObject({ track: "v1", time: 2, valid: true, insert: true, hint: "Insert at 0:02.00" });
    expect(dropTarget(edit, { track: trackOf(edit, "v1") }, 5.6, video, view)).toMatchObject({ time: 6, insert: true, hint: "Insert at 0:06.00" });
  });

  it("still makes the first video the main video rather than inserting it", () => {
    const empty = timeline();
    expect(dropTarget(empty, { track: trackOf(empty, "v1") }, 0, video, view)).toMatchObject({ valid: true, insert: false, hint: "Becomes the main video (V1)" });
  });

  it("lets a main-video piece go onto V2 at the time it's dropped", () => {
    const piece: DragPayload = { ...video, media: "a", piece: { from: 0, length: 4 } };
    expect(dropTarget(edit, { track: trackOf(edit, "v2") }, 3.3, piece, view)).toMatchObject({ track: "v2", time: 3.3, valid: true, hint: "V2 at 0:03.30" });
  });

  it("keeps placed clips off the main video", () => {
    const moving: DragPayload = { ...video, move: "p1" };
    expect(dropTarget(edit, { track: trackOf(edit, "v1") }, 1, moving, view)).toMatchObject({ valid: false, reason: "Placed clips stay off the main video" });
  });

  it("makes a new track of the right kind from either new-track slot", () => {
    expect(dropTarget(edit, { newTrack: "audio" }, 3.3, audio, view)).toMatchObject({ track: "new", newKind: "audio", valid: true, hint: "a new audio track at 0:03.30" });
    expect(dropTarget(edit, { newTrack: "audio" }, 1, video, view)).toMatchObject({ track: "new", newKind: "video", valid: true, hint: "a new video track at 0:01.00" });
    expect(dropTarget(edit, { newTrack: "video" }, 1, audio, view)).toMatchObject({ track: "new", newKind: "audio", valid: true, hint: "a new audio track at 0:01.00" });
  });

  it("refuses files from the computer unless every one suits the lane", () => {
    const mixed: DragPayload = { kind: "video", label: "2 files", length: 3, kinds: ["video", "audio"] };
    expect(dropTarget(edit, { track: trackOf(edit, "v2") }, 1, mixed, view)).toMatchObject({ valid: false, reason: "Sound goes on an audio track" });
  });
});
