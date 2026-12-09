// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from "vitest";
import { loadView, type View } from "./prefs";

const DEFAULTS: View = {
  theme: "dark",
  tab: "media",
  sizes: { side: 336, agent: 320, timeline: 312 },
  trackHeights: {},
  agentHidden: false,
  linked: true,
  snap: true,
};

function storage(values: Record<string, string>): void {
  vi.stubGlobal("window", { localStorage: { getItem: (key: string) => values[key] ?? null, setItem: () => undefined } });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("loadView", () => {
  it("uses the defaults without any storage", () => {
    expect(loadView()).toEqual(DEFAULTS);
  });

  it("uses the defaults when storage throws", () => {
    vi.stubGlobal("window", {
      localStorage: {
        getItem: () => {
          throw new Error("denied");
        },
      },
    });
    expect(loadView()).toEqual(DEFAULTS);
  });

  it("uses the defaults when the saved layout isn't JSON or isn't an object", () => {
    storage({ "denkocut.layout": "{not json" });
    expect(loadView()).toEqual(DEFAULTS);
    storage({ "denkocut.layout": "42" });
    expect(loadView()).toEqual(DEFAULTS);
    storage({ "denkocut.layout": "null" });
    expect(loadView()).toEqual(DEFAULTS);
  });

  it("keeps saved values that are in range", () => {
    storage({
      "denkocut.theme": "light",
      "denkocut.layout": JSON.stringify({ tab: "media", sizes: { side: 220, agent: 560, timeline: 400 }, trackHeights: { v2: 96.4 }, agentHidden: true, linked: false, snap: false }),
    });
    expect(loadView()).toEqual({ theme: "light", tab: "media", sizes: { side: 220, agent: 560, timeline: 400 }, trackHeights: { v2: 96 }, agentHidden: true, linked: false, snap: false });
  });

  it("puts back the default for each value that is out of range or the wrong type", () => {
    storage({
      "denkocut.theme": "purple",
      "denkocut.layout": JSON.stringify({ tab: "nowhere", sizes: { side: 9999, agent: "wide", timeline: 100 }, trackHeights: { v1: 2, v2: 500, a1: "tall", a2: 60 }, agentHidden: "yes", linked: 0, snap: null }),
    });
    expect(loadView()).toEqual({ ...DEFAULTS, trackHeights: { a2: 60 } });
  });

  it("ignores track heights that aren't a map", () => {
    storage({ "denkocut.layout": JSON.stringify({ trackHeights: "tall", sizes: "big" }) });
    expect(loadView()).toEqual(DEFAULTS);
  });
});
