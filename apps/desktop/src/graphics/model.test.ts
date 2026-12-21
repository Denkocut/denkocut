import { describe, expect, it } from "vitest";
import { TimelineV2Schema } from "../engine/timeline";
import { placed as placedItem } from "../timeline/testTimeline";
import { frameAt, graphicTime, placedGraphics, placedName, type PlacedGraphic } from "./model";

const placed = (over: Partial<PlacedGraphic> = {}): PlacedGraphic => ({
  id: "p1",
  track: "v2",
  z: 12,
  outStart: 10,
  outEnd: 14,
  srcIn: 0,
  speed: 1,
  status: "applied",
  hidden: false,
  graphic: { layout: "stat", main: "40%", small: "", seconds: 4 },
  drawnOver: null,
  ...over,
});

describe("graphicTime", () => {
  it("is the time inside the graphic while it's on the timeline, and null outside it", () => {
    expect(graphicTime(placed(), 9.99)).toBeNull();
    expect(graphicTime(placed(), 10)).toBe(0);
    expect(graphicTime(placed(), 12.5)).toBe(2.5);
    expect(graphicTime(placed(), 14)).toBeNull();
  });

  it("follows a trimmed start and the speed, never past the graphic's end", () => {
    const g = placed({ srcIn: 1, speed: 2, outEnd: 12 });
    expect(graphicTime(g, 10)).toBe(1);
    expect(graphicTime(g, 11)).toBe(3);
    expect(graphicTime(g, 11.9)).toBe(4);
  });
});

describe("frameAt", () => {
  it("shows each frame from its own time until the next one's", () => {
    expect(frameAt(0, 30, 120)).toBe(0);
    expect(frameAt(0.02, 30, 120)).toBe(0);
    expect(frameAt(1 / 30, 30, 120)).toBe(1);
    expect(frameAt(0.7, 30, 120)).toBe(21);
    expect(frameAt(2, 25, 100)).toBe(50);
  });

  it("holds the last frame from the end on, and the first before the start", () => {
    expect(frameAt(4, 30, 120)).toBe(119);
    expect(frameAt(9, 30, 120)).toBe(119);
    expect(frameAt(-0.5, 30, 120)).toBe(0);
  });
});

describe("placedGraphics", () => {
  const item = (id: string, out_start: number, out_end: number, extra: Record<string, unknown> = {}) => ({
    id,
    track: "v2",
    src_in: 0,
    length: out_end - out_start,
    gain_db: 0,
    out_start,
    out_end,
    status: "applied",
    ...extra,
  });
  // The main video in pieces (source start, source end, output start), a key phrase from `phraseAt` for 3 s, a list and a mark on a picture.
  const timeline = (pieces: [number, number, number][], phraseAt = 4, scale = 100) =>
    TimelineV2Schema.parse({
      duration: 12,
      fps: 30,
      levels_per_second: 10,
      segments: pieces.map(([src_start, src_end, out_start]) => ({ media_id: "m1", src_start, src_end, out_start, out_end: out_start + src_end - src_start })),
      cuts: [],
      captions: { enabled: false, cues: [] },
      tracks: [
        {
          id: "v2",
          kind: "video",
          name: "V2",
          label: "Overlay",
          main: false,
          hidden: false,
          muted: false,
          locked: false,
          accepts: ["video", "image"],
          items: [
            item("phrase", phraseAt, phraseAt + 3, { kind: "graphic", graphic: { layout: "phrase", main: "We grew 40%", seconds: 3 } }),
            item("list", 8, 11, { kind: "graphic", graphic: { layout: "list", main: "One; Two", seconds: 3 } }),
            item("pic", 0, 3, { media_id: "m2", transform: { scale, x: 0, y: 0, rotation: 0, opacity: 100 } }),
          ],
        },
        {
          id: "v3",
          kind: "video",
          name: "V3",
          label: "",
          main: false,
          hidden: false,
          muted: false,
          locked: false,
          accepts: ["video", "image"],
          items: [item("mark", 0, 3, { kind: "graphic", graphic: { layout: "mark", main: "", seconds: 3, on: "pic" } })],
        },
      ],
    });
  const over = (t: ReturnType<typeof timeline>) => Object.fromEntries(placedGraphics(t).map((g) => [g.id, JSON.stringify(g.drawnOver)]));

  it("redraws a key phrase when a cut lands inside it, not when a cut before it moves it with its words", () => {
    const whole = over(timeline([[0, 12, 0]])).phrase;
    // Half a second cut from its middle: its words come up at other times.
    expect(over(timeline([[0, 5, 0], [5.5, 12.5, 5]])).phrase).not.toBe(whole);
    // Half a second cut before it: it starts half a second sooner, over the same words.
    expect(over(timeline([[0, 1, 0], [1.5, 12.5, 1]], 3.5)).phrase).toBe(whole);
  });

  it("redraws a stage when the speaker's piece moves under it, and a key phrase only for its words", () => {
    const withStage = (keyframes: { at: number; values: { x: number } }[] | null) => {
      const t = timeline([[0, 12, 0]]);
      const stage = item("stage", 0, 4, { kind: "graphic", graphic: { layout: "stage", main: "Reviews sell", seconds: 4 } });
      return over(
        TimelineV2Schema.parse({
          ...t,
          segments: [{ ...t.segments[0]!, keyframes }],
          tracks: [{ ...t.tracks[0]!, items: [...t.tracks[0]!.items, stage] }, ...t.tracks.slice(1)],
        }),
      );
    };
    const still = withStage(null);
    const moved = withStage([{ at: 0.4, values: { x: 21 } }]);
    expect(moved.stage).not.toBe(still.stage);
    expect(moved.phrase).toBe(still.phrase);
  });

  it("redraws a drawing when any of its parts changes, and when a cut lands inside it", () => {
    const withDrawing = (pieces: [number, number, number][], fill: string) => {
      const t = timeline(pieces);
      const drawing = { parts: [{ rect: [200, 300, 400, 200], fill, on: "grew" }] };
      const placed = item("drawing", 4, 7, { kind: "graphic", graphic: { layout: "drawing", main: "", seconds: 3, drawing } });
      const g = placedGraphics(TimelineV2Schema.parse({ ...t, tracks: [{ ...t.tracks[0]!, items: [placed] }] }))[0]!;
      return { layout: g.graphic.layout, key: JSON.stringify([g.graphic, g.drawnOver]) };
    };
    const ink = withDrawing([[0, 12, 0]], "ink");
    expect(ink.layout).toBe("drawing");
    expect(withDrawing([[0, 12, 0]], "accent").key).not.toBe(ink.key);
    expect(withDrawing([[0, 5, 0], [5.5, 12.5, 5]], "ink").key).not.toBe(ink.key);
  });

  it("redraws a mark when its picture moves, and keeps every layout's content", () => {
    expect(over(timeline([[0, 12, 0]], 4, 120)).mark).not.toBe(over(timeline([[0, 12, 0]])).mark);
    const layouts = placedGraphics(timeline([[0, 12, 0]])).map((g) => [g.id, g.graphic.layout]);
    expect(layouts).toEqual([
      ["phrase", "phrase"],
      ["list", "list"],
      ["mark", "mark"],
    ]);
  });
});

describe("placedName", () => {
  it("names a file by its name and a graphic by its words", () => {
    expect(placedName(placedItem("p1", "v2", 0, 4, { file: "D:/clips/city.mp4" }))).toBe("city.mp4");
    expect(placedName(placedItem("p2", "v2", 0, 4, { file: "", graphic: { layout: "stat", main: "3× faster" } }))).toBe("Graphic “3× faster”");
    expect(placedName(placedItem("p3", "v2", 0, 4, { file: "" }))).toBe("Graphic");
  });
});
