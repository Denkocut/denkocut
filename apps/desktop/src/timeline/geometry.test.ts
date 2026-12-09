// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { edgeScrollSpeed, editPoints, maxZoom, rulerLabel, sequenceBoundaries, snapTime, ticks, waveBars, zoomStep } from "./geometry";
import { pieces, placed, timeline } from "./testTimeline";

describe("edgeScrollSpeed", () => {
  // The lanes show from x 200 to x 1000.
  it("doesn't scroll away from the edges", () => {
    expect(edgeScrollSpeed(600, 200, 1000)).toBe(0);
    expect(edgeScrollSpeed(240, 200, 1000)).toBe(0);
    expect(edgeScrollSpeed(960, 200, 1000)).toBe(0);
  });

  it("scrolls toward the edge the pointer is near, faster the closer it gets", () => {
    expect(edgeScrollSpeed(980, 200, 1000)).toBeGreaterThan(0);
    expect(edgeScrollSpeed(220, 200, 1000)).toBeLessThan(0);
    expect(edgeScrollSpeed(1000, 200, 1000)).toBeGreaterThan(edgeScrollSpeed(980, 200, 1000));
  });

  it("keeps speeding up past the edge, up to a limit", () => {
    expect(edgeScrollSpeed(1080, 200, 1000)).toBeGreaterThan(edgeScrollSpeed(1000, 200, 1000));
    expect(edgeScrollSpeed(5000, 200, 1000)).toBe(edgeScrollSpeed(9000, 200, 1000));
    expect(edgeScrollSpeed(-5000, 200, 1000)).toBe(-edgeScrollSpeed(9000, 200, 1000));
  });
});

describe("snapTime", () => {
  // 100 px a second: 1 px is 0.01 s.
  const PPS = 100;

  it("snaps to the nearest point within 8 px", () => {
    expect(snapTime(5.07, [5], PPS, true)).toBe(5);
    expect(snapTime(5.04, [5, 5.05], PPS, true)).toBe(5.05);
  });

  it("leaves a time more than 8 px from every point", () => {
    expect(snapTime(5.09, [5], PPS, true)).toBe(5.09);
  });

  it("snaps to the start within 12 px", () => {
    expect(snapTime(0.11, [], PPS, true)).toBe(0);
    expect(snapTime(0.13, [], PPS, true)).toBe(0.13);
  });

  it("does nothing with snapping off", () => {
    expect(snapTime(5.07, [5], PPS, false)).toBe(5.07);
    expect(snapTime(0.05, [], PPS, false)).toBe(0.05);
  });
});

describe("ticks", () => {
  it("spaces ticks at least 72 px apart on a round step", () => {
    expect(ticks(30, 10)).toEqual([0, 10, 20, 30]);
    expect(ticks(1.5, 200)).toEqual([0, 0.5, 1, 1.5]);
    expect(ticks(130, 1)).toEqual([0, 120]);
  });

  it("marks only the stretch asked for, so a two-hour ruler zoomed all the way in still reaches the end", () => {
    expect(ticks(7200, 400, 7198, 7300)).toEqual([7198, 7198.5, 7199, 7199.5, 7200]);
  });
});

describe("editPoints", () => {
  it("lists the start, end, cuts and placed edges once each, in order", () => {
    const tl = timeline({ segments: pieces(["a", 0, 2], ["b", 0, 3]), items: [placed("p1", "v2", 1, 2.0004), placed("p2", "a2", 4.5, 5)] });
    expect(editPoints(tl)).toEqual([0, 1, 2, 4.5, 5]);
  });
});

describe("sequenceBoundaries", () => {
  it("joins only between different clips, not inside a split clip", () => {
    const tl = timeline({ segments: pieces(["a", 0, 2], ["a", 2, 4], ["b", 0, 1]) });
    expect(sequenceBoundaries(tl)).toEqual([0, 4, 5]);
  });

  it("is just the start for an empty main video", () => {
    expect(sequenceBoundaries(timeline())).toEqual([0]);
  });
});

describe("zoomStep", () => {
  it("steps through the zoom levels and stops at each end", () => {
    expect(zoomStep(1, 1)).toBe(1.5);
    expect(zoomStep(4, -1)).toBe(3);
    expect(zoomStep(1, -1)).toBe(1);
    expect(zoomStep(8, 1)).toBe(8);
  });

  it("goes past 8× on a long project, up to its closest zoom", () => {
    expect(zoomStep(8, 1, 100)).toBe(12);
    expect(zoomStep(64, 1, 100)).toBe(96);
    expect(zoomStep(96, 1, 100)).toBe(100);
    expect(zoomStep(100, 1, 100)).toBe(100);
    expect(zoomStep(100, -1, 100)).toBe(96);
  });
});

describe("maxZoom", () => {
  it("zooms close enough to read words, however long the project", () => {
    // 400 px a second at the closest zoom.
    expect(maxZoom(7200, 800)).toBe(3600);
    expect(maxZoom(60, 800)).toBe(30);
  });

  it("keeps 8× for a short project", () => {
    expect(maxZoom(15, 800)).toBe(8);
  });
});

describe("waveBars", () => {
  it("keeps every level when each gets a pixel or more", () => {
    expect(waveBars([10, 200, 30], 300)).toEqual([10, 200, 30]);
  });

  it("draws one bar per pixel at most, the loudest level in it, so a peak never disappears", () => {
    const levels = Array.from({ length: 600 }, (_, i) => (i === 301 ? 250 : 5));
    const bars = waveBars(levels, 24);
    expect(bars).toHaveLength(24);
    expect(bars[12]).toBe(250);
    expect(bars.filter((b) => b === 250)).toHaveLength(1);
    expect(waveBars(levels, 0.4)).toEqual([250]);
  });
});

describe("rulerLabel", () => {
  it("reads minutes and seconds, with hours past the first hour", () => {
    expect(rulerLabel(65)).toBe("1:05");
    expect(rulerLabel(65.5)).toBe("1:05.5");
    expect(rulerLabel(7198)).toBe("1:59:58");
    expect(rulerLabel(3600.5)).toBe("1:00:00.5");
  });
});
