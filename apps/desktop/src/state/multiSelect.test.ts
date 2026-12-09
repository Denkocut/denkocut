// SPDX-License-Identifier: AGPL-3.0-only
import { beforeEach, describe, expect, it } from "vitest";
import { shiftPick } from "./multiSelect";
import { useApp, type Selection } from "./store";

const a: Selection = { kind: "piece", media: "a", from: 0, to: 4, file: "a.mp4", at: 2 };
const b: Selection = { kind: "piece", media: "b", from: 0, to: 2, file: "b.mp4", at: 5 };
const c: Selection = { kind: "placed", id: "p1" };

describe("shiftPick", () => {
  beforeEach(() => useApp.setState({ tab: "color", selected: a, selectedMore: [] }));

  it("adds clips while Color is open, and takes one out again", () => {
    expect(shiftPick(b)).toBe(true);
    expect(shiftPick(c)).toBe(true);
    expect(useApp.getState().selectedMore).toEqual([b, c]);
    shiftPick({ ...b });
    expect(useApp.getState().selectedMore).toEqual([c]);
    expect(useApp.getState().selected).toBe(a);
  });

  it("hands the first pick on to the next one when it's taken out", () => {
    shiftPick(b);
    shiftPick({ ...a });
    expect(useApp.getState()).toMatchObject({ selected: b, selectedMore: [] });
  });

  it("is a plain click outside Color", () => {
    useApp.setState({ tab: "inspector" });
    expect(shiftPick(b)).toBe(false);
    expect(useApp.getState().selectedMore).toEqual([]);
  });

  it("picks one clip again after a plain click or leaving Color", () => {
    shiftPick(b);
    useApp.setState({ selected: { ...a } });
    expect(useApp.getState().selectedMore).toEqual([]);
    shiftPick(b);
    useApp.setState({ tab: "media" });
    expect(useApp.getState().selectedMore).toEqual([]);
  });
});
