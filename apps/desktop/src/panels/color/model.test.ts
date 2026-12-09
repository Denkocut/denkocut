// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { pieces, placed, timeline } from "../../timeline/testTimeline";
import {
  addPoint,
  applyPatch,
  changedSections,
  curvePath,
  describeMatch,
  gradeArgs,
  gradeClips,
  gradePlaces,
  lookChips,
  movePoint,
  nearestPoint,
  neutralGrade,
  nudgePoint,
  nudgePuck,
  parseGrade,
  pictureClips,
  pointToAdd,
  puckFromPointer,
  puckPosition,
  puckText,
  removePoint,
  targetText,
  waitingGrade,
  whyUngradeable,
  type Point,
} from "./model";

describe("parseGrade", () => {
  it("reads the grade command's own form: values, and wheels, curves and ranges as name lists", () => {
    const g = parseGrade({
      look: "warm",
      exposure: 0.5,
      contrast: 12,
      wheel: ["shadows:0.1,-0.2,0", "highlights:0,0.3,-0.1"],
      curve: ["luma:25/20,75/80", "red:"],
      hsl: ["blues:-10,20,0"],
      vignette: "40,60,50",
      skin_protect: true,
      color_space: "slog3",
      lut: "D:/luts/rec709.cube",
      intensity: 80,
    });
    expect(g).toMatchObject({ look: "warm", exposure: 0.5, contrast: 12, skin_protect: true, color_space: "slog3", lut: "D:/luts/rec709.cube", intensity: 80 });
    expect(g.wheels.shadows).toEqual({ x: 0.1, y: -0.2, l: 0 });
    expect(g.wheels.highlights).toEqual({ x: 0, y: 0.3, l: -0.1 });
    expect(g.curves.luma).toEqual([
      [25, 20],
      [75, 80],
    ]);
    expect(g.curves.red).toEqual([]);
    expect(g.hsl.blues).toEqual({ h: -10, s: 20, l: 0 });
    expect(g.vignette).toEqual({ amount: 40, feather: 60, roundness: 50 });
  });

  it("reads nested objects too, and leaves the fixed curve ends out", () => {
    const g = parseGrade({
      wheels: { midtones: { x: 0.2, y: 0.1, l: 0 } },
      curves: { blue: [[0, 0], [50, 60], [100, 100]] },
      hsl: { reds: { h: 5, s: 0, l: 0 } },
      vignette: { amount: 10, feather: 20, roundness: 30 },
    });
    expect(g.wheels.midtones).toEqual({ x: 0.2, y: 0.1, l: 0 });
    expect(g.curves.blue).toEqual([[50, 60]]);
    expect(g.hsl.reds.h).toBe(5);
    expect(g.vignette.roundness).toBe(30);
  });

  it("reads anything missing or odd as neutral, and keeps values in range", () => {
    expect(parseGrade(null)).toEqual(neutralGrade());
    const g = parseGrade({ look: "sepia", exposure: 9, contrast: "x", wheel: ["sideways:1,2,3", "shadows:1"], lut: "none", color_space: 4 });
    expect(g.look).toBe("none");
    expect(g.exposure).toBe(4);
    expect(g.contrast).toBe(0);
    expect(g.wheels.shadows).toEqual({ x: 0, y: 0, l: 0 });
    expect(g.lut).toBeNull();
    expect(g.color_space).toBe("rec709");
  });
});

describe("gradePlaces", () => {
  it("puts every clip being graded in one grade command", () => {
    expect(gradePlaces([{ target: { at: 1.5 } }])).toEqual({ at: [1.5] });
    expect(gradePlaces([{ target: { at: 1.5 } }, { target: { item: "p3" } }, { target: { at: 7 } }])).toEqual({ at: [1.5, 7], item: ["p3"] });
    expect(gradePlaces([])).toEqual({});
  });
});

describe("gradeArgs", () => {
  it("writes a change as the grade command's input", () => {
    expect(gradeArgs({ exposure: 0.30000000004, look: "film" })).toEqual({ exposure: 0.3, look: "film" });
    expect(
      gradeArgs({
        wheels: { shadows: { x: 0.12, y: -0.5, l: 0 } },
        curves: { luma: [[25, 20], [75, 80]], red: [] },
        hsl: { greens: { h: -5, s: 10, l: 0 } },
        vignette: { amount: 40, feather: 60, roundness: 50 },
      }),
    ).toEqual({ wheel: ["shadows:0.12,-0.5,0"], curve: ["luma:25/20,75/80", "red:"], hsl: ["greens:-5,10,0"], vignette: "40,60,50" });
  });

  it("takes a LUT away as \"none\" and round-trips through parseGrade", () => {
    expect(gradeArgs({ lut: null })).toEqual({ lut: "none" });
    const patch = { temperature: 20, wheels: { midtones: { x: 0.1, y: 0.2, l: -0.3 } }, curves: { green: [[40, 50]] as Point[] } };
    expect(parseGrade(gradeArgs(patch))).toEqual(applyPatch(neutralGrade(), patch));
  });

  it("writes skin as exposure,saturation,hue and round-trips the newer settings", () => {
    expect(gradeArgs({ skin: { exposure: 0.25, saturation: -10, hue: -4 } })).toEqual({ skin: "0.25,-10,-4" });
    const patch = { look: "warm" as const, look_strength: 40, skin: { exposure: 0.2, saturation: 0, hue: 3 }, density: 30, denoise: 25, clarity: 15, rolloff: true, lut: "cam.cube", lut_input: "camera" as const };
    expect(parseGrade(gradeArgs(patch))).toEqual(applyPatch(neutralGrade(), patch));
  });
});

describe("changedSections", () => {
  it("marks the sections that differ from neutral", () => {
    const g = applyPatch(neutralGrade(), { exposure: 1, hsl: { reds: { h: 0, s: 10, l: 0 } }, lut: "a.cube" });
    expect(changedSections(g)).toEqual({ look: false, basic: true, wheels: false, curves: false, hsl: true, skin: false, detail: false, footage: true });
  });

  it("counts the look's strength, a skin change and the finishing settings", () => {
    const g = applyPatch(neutralGrade(), { look_strength: 50, skin: { exposure: 0, saturation: 0, hue: 2 }, rolloff: true });
    expect(changedSections(g)).toMatchObject({ look: true, skin: true, detail: true, basic: false });
  });

  it("puts face and background exposure with skin, and sends them as stops", () => {
    const patch = { face_exposure: 0.3, background_exposure: -0.5 };
    expect(gradeArgs(patch)).toEqual(patch);
    expect(parseGrade({ face_exposure: 5 }).face_exposure).toBe(2);
    expect(changedSections(applyPatch(neutralGrade(), patch))).toMatchObject({ skin: true, basic: false });
  });
});

describe("colour wheels", () => {
  it("turns a pointer into a puck with y up, kept inside the circle", () => {
    expect(puckFromPointer(25, -50, 100)).toEqual({ x: 0.25, y: 0.5 });
    expect(puckFromPointer(300, 0, 100)).toEqual({ x: 1, y: 0 });
    const far = puckFromPointer(100, 100, 100);
    expect(Math.hypot(far.x, far.y)).toBeCloseTo(1, 1);
    expect(puckFromPointer(0, 0, 0)).toEqual({ x: 0, y: 0 });
  });

  it("places the puck back where the pointer was", () => {
    const p = puckFromPointer(30, 20, 100);
    expect(puckPosition(p)).toEqual({ left: 65, top: 60 });
  });

  it("nudges with the arrow keys, further with Shift, never out of the circle", () => {
    expect(nudgePuck({ x: 0, y: 0 }, "ArrowUp", false)).toEqual({ x: 0, y: 0.02 });
    expect(nudgePuck({ x: 0, y: 0 }, "ArrowLeft", true)).toEqual({ x: -0.1, y: 0 });
    expect(nudgePuck({ x: 1, y: 0 }, "ArrowRight", true)).toEqual({ x: 1, y: 0 });
    expect(nudgePuck({ x: 0, y: 0 }, "Enter", false)).toBeNull();
  });

  it("says what the puck does in words", () => {
    expect(puckText({ x: 0, y: 0 })).toBe("Neutral");
    expect(puckText({ x: -0.07, y: 0.29 })).toBe("Toward red, 30%");
    expect(puckText({ x: 0.5, y: 0 })).toBe("Toward blue, 50%");
    expect(puckText({ x: -0.5, y: -0.5 })).toMatch(/^Toward green/);
  });
});

describe("curves", () => {
  const two: Point[] = [
    [25, 20],
    [75, 80],
  ];

  it("adds a point where clicked, in input order", () => {
    expect(addPoint(two, [50.4, 49.6])).toEqual({ points: [[25, 20], [50, 50], [75, 80]], index: 1 });
    expect(addPoint([], [0, 30]).points).toEqual([[1, 30]]);
  });

  it("moves the existing point instead of stacking a second one on it", () => {
    expect(addPoint(two, [25, 40])).toEqual({ points: [[25, 40], [75, 80]], index: 0 });
  });

  it("keeps a moved point between its neighbours and inside the box", () => {
    expect(movePoint(two, 0, [90, 120])).toEqual([
      [74, 100],
      [75, 80],
    ]);
    expect(movePoint(two, 1, [100, -5])).toEqual([
      [25, 20],
      [99, 0],
    ]);
  });

  it("removes a point, and finds the one near the pointer", () => {
    expect(removePoint(two, 0)).toEqual([[75, 80]]);
    expect(nearestPoint(two, [27, 22], 5)).toBe(0);
    expect(nearestPoint(two, [50, 50], 5)).toBe(-1);
  });

  it("nudges a point with the arrow keys (output up and down, input left and right)", () => {
    expect(nudgePoint(two, 0, "ArrowUp", false)).toEqual([
      [25, 21],
      [75, 80],
    ]);
    expect(nudgePoint(two, 1, "ArrowRight", true)).toEqual([
      [25, 20],
      [85, 80],
    ]);
    expect(nudgePoint(two, 3, "ArrowUp", false)).toBeNull();
  });

  it("adds a keyboard point in the widest stretch, on the line", () => {
    expect(pointToAdd([])).toEqual([50, 50]);
    expect(pointToAdd([[20, 10]])).toEqual([60, 55]);
  });

  it("draws the straight line when there are no points", () => {
    expect(curvePath([])).toBe("M0 100 C33.33 66.67 66.67 33.33 100 0");
    expect(curvePath(two)).toMatch(/^M0 100 C.* 25 80 C.* 75 20 C.* 100 0$/);
  });
});

describe("what's graded", () => {
  // take-1 plays 0–4 s, take-3 4–10 s; a still on V2 2–5 s, a sound on A2.
  const segs = pieces(["take-1", 0, 4], ["take-3", 2, 8]).map((s, i) => (i === 1 ? { ...s, graded: true, grade: { exposure: 1 } } : s));
  const tl = timeline({
    segments: segs,
    items: [placed("p1", "v2", 2, 5, { media_kind: "image" }), placed("p2", "a2", 0, 6, { media_kind: "audio" })],
    lock: ["v1"],
  });
  const first = { kind: "piece" as const, media: "take-1", from: 0, to: 4, file: "take-1.mp4", at: 2 };
  const second = { kind: "piece" as const, media: "take-3", from: 2, to: 8, file: "take-3.mp4", at: 7 };

  it("grades a piece by a time inside it and a placed picture by its id", () => {
    const clips = gradeClips(tl, [second, { kind: "placed", id: "p1" }]);
    expect(clips.map((c) => c.target)).toEqual([{ at: 7 }, { item: "p1" }]);
    expect(clips[0]).toMatchObject({ file: "take-3.mp4", track: "V1", start: 4, end: 10, graded: true, locked: true });
    expect(clips[0]!.grade.exposure).toBe(1);
    expect(clips[1]).toMatchObject({ locked: false, waiting: false, graded: false });
  });

  it("leaves out sounds, a piece's sound side, duplicates and missing clips", () => {
    expect(gradeClips(tl, [{ kind: "placed", id: "p2" }, { ...first, side: "sound" }, first, first, { kind: "placed", id: "gone" }, null])).toHaveLength(1);
  });

  it("says why a selection has nothing to grade", () => {
    expect(whyUngradeable(tl, null)).toBe("nothing");
    expect(whyUngradeable(tl, { kind: "placed", id: "p2" })).toBe("sound");
    expect(whyUngradeable(tl, { kind: "gap", from: 1, to: 2 })).toBe("gap");
    expect(whyUngradeable(tl, { kind: "marker", id: "k", label: "" })).toBe("other");
  });

  it("writes the target bar for one clip and for several", () => {
    expect(targetText(gradeClips(tl, [second]))).toEqual({ name: "take-3.mp4", meta: "V1, 0:04–0:10" });
    expect(targetText(gradeClips(tl, [first, second, { kind: "placed", id: "p1" }]))).toEqual({ name: "3 clips", meta: "Each change goes on all of them" });
    expect(targetText([]).name).toBe("No clip selected");
  });

  it("grades every clip on a picked track, and says sound tracks have nothing to grade", () => {
    const track = { kind: "track", id: "v1" } as const;
    expect(gradeClips(tl, [track]).map((c) => c.file)).toEqual(["take-1.mp4", "take-3.mp4"]);
    expect(targetText(gradeClips(tl, [track]), "V1")).toEqual({ name: "Every clip on V1", meta: "2 clips" });
    expect(whyUngradeable(tl, { kind: "track", id: "a1" })).toBe("sound");
  });

  it("lists every picture in time order for previous and next", () => {
    expect(pictureClips(tl).map((s) => (s.kind === "placed" ? s.id : s.kind === "piece" ? s.media : ""))).toEqual(["take-1", "p1", "take-3"]);
  });
});

describe("describeMatch", () => {
  it("says what a match changes on a take, in words", () => {
    expect(describeMatch({ exposure: 0.304, temperature: -12.4, saturation: 0 })).toBe("Exposure +0.3 stops, temperature −12");
    expect(describeMatch({})).toBe("Already matches");
    expect(describeMatch({ exposure: 0, skin_hue: -14 })).toBe("Skin hue −14°");
    expect(describeMatch({ wheel: ["shadows:0.1,0,0"] })).toBe("Small color corrections");
  });
});

describe("waitingGrade", () => {
  const op = (type: string, media_id?: string, steps?: { type: string; media_id: string }[]) => ({ type, media_id, steps });
  it("finds a colour change waiting on this take, not on another or already decided", () => {
    const list = [
      { id: "p1", status: "applied", operation: op("grade", "m1") },
      { id: "p2", status: "proposed", operation: op("cut", "m1") },
      { id: "p3", status: "proposed", operation: op("grade", "m2") },
      { id: "p4", status: "proposed", operation: op("batch", undefined, [{ type: "grade", media_id: "m1" }]) },
    ];
    expect(waitingGrade(list, "m2")).toBe("p3");
    expect(waitingGrade(list, "m3")).toBeNull();
    expect(waitingGrade([{ id: "p5", status: "proposed", operation: op("match", undefined, [{ type: "grade", media_id: "m1" }]) }], "m1")).toBe("p5");
    // As the engine records them: a match is steps of set_grade naming `media`; a piece's grade names its footage's `range`.
    const match = { id: "p6", status: "proposed", operation: { type: "steps", steps: [{ type: "set_grade", media: "m1" }] } };
    expect(waitingGrade([match], "m1")).toBe("p6");
    expect(waitingGrade([match], "m2")).toBeNull();
    expect(waitingGrade([{ id: "p7", status: "proposed", operation: { type: "set_grade", range: { media_id: "m2" } } }], "m2")).toBe("p7");
  });
});

describe("lookChips", () => {
  const rgb = (c: string) => (c.match(/\d+/g) ?? []).map(Number);
  const chroma = (c: string) => Math.max(...rgb(c)) - Math.min(...rgb(c));

  it("shows the sample as filmed for no look, and each look's direction", () => {
    expect(lookChips("none")).toEqual(["rgb(124 156 196)", "rgb(200 150 122)", "rgb(104 136 92)", "rgb(46 48 54)"]);
    const warmSky = rgb(lookChips("warm")[0]!);
    const coolSky = rgb(lookChips("cool")[0]!);
    expect(warmSky[2]! - warmSky[0]!).toBeLessThan(coolSky[2]! - coolSky[0]!);
    expect(chroma(lookChips("muted")[1]!)).toBeLessThan(chroma(lookChips("none")[1]!));
    expect(chroma(lookChips("punchy")[1]!)).toBeGreaterThan(chroma(lookChips("none")[1]!));
    expect(rgb(lookChips("film")[3]!)[0]).toBeGreaterThan(46);
  });
});
