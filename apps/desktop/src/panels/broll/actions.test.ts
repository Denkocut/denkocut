import { describe, expect, it } from "vitest";
import type { PlacedItem } from "../../engine/timeline";
import { useApp } from "../../state/store";
import { placed, timeline } from "../../timeline/testTimeline";
import { draftOf } from "./actions";
import type { Moment } from "./model";

const moment: Moment = { id: "mo1", words: "m1.w1..m1.w4", quote: "the queue fans out", at: 1, kind: "graphic", brief: "", state: "placed", item: "p9" };

function onV2(graphic: Record<string, unknown>): void {
  const item = { ...placed("p9", "v2", 1, 5, { media_id: "" }), graphic } as PlacedItem;
  useApp.setState({ timeline: timeline({ items: [item] }) });
}

describe("a moment's draft", () => {
  it("opens a drawing as a drawing, with the moment's words ready for a layout to replace it", () => {
    onV2({ layout: "drawing", main: "", small: "", seconds: 4, drawing: { parts: [{ rect: [0, 0, 10, 10] }] } });
    const d = draftOf(moment);
    expect(d.drawing).toBe(true);
    expect(d.mark).toBe(false);
    expect(d.graphic.main).toBe("the queue fans out");
  });

  it("opens a stat with its own words", () => {
    onV2({ layout: "stat", main: "40%", small: "faster", seconds: 4 });
    const d = draftOf(moment);
    expect(d.drawing).toBe(false);
    expect(d.graphic).toMatchObject({ layout: "stat", main: "40%", small: "faster" });
  });
});
