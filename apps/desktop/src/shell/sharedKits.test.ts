// SPDX-License-Identifier: AGPL-3.0-only

import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockCloud } from "../cloud/mock";

const mock = createMockCloud("pro", { latency: 0 });
const local = { brandKit: null as null | Record<string, unknown> };
const saved: Record<string, unknown>[] = [];
let prefs = "";

vi.mock("../cloud", () => ({ cloud: () => mock }));
vi.mock("../lib/bridge", () => ({ inTauri: false }));
vi.mock("../panels/broll/actions", () => ({
  useBroll: { getState: () => local },
  loadBrandKit: async () => undefined,
  saveBrandKit: async (input: Record<string, unknown>) => {
    saved.push(input);
    return input;
  },
}));
vi.mock("../taste/study", () => ({
  readPreferences: async () => ({ body: prefs }),
  savePreferences: async (body: string) => {
    prefs = body;
    return { body };
  },
}));

const { shareKit, applySharedKit, sharePreferences, applySharedPreferences } = await import("./sharedKits");

beforeEach(() => {
  saved.length = 0;
});

describe("shared brand kits", () => {
  it("refuse to share before there's a kit on this computer", async () => {
    local.brandKit = { logo: null, font: null, colors: [], caption_style: null, path: null };
    await expect(shareKit("Northwind", null)).rejects.toThrow("Save a brand kit on this computer first");
  });

  it("share this computer's kit, then bring it back onto another in place of its own", async () => {
    local.brandKit = { logo: null, font: "Inter", colors: ["#D9A441", "#F4F1EA"], caption_style: "boxed", path: null };
    const kit = await shareKit("Northwind", null);
    expect(kit).toMatchObject({ name: "Northwind", font: "Inter", colors: ["#D9A441", "#F4F1EA"], caption_style: "boxed" });

    local.brandKit = { ...local.brandKit, caption_style: "an old style", colors: ["#111111"] };
    const updated = await shareKit("Northwind", kit.id);
    expect(updated).toMatchObject({ id: kit.id, colors: ["#111111"], caption_style: null });
    expect((await mock.kits()).kits).toHaveLength(1);

    await applySharedKit(updated);
    expect(saved).toEqual([{ clear: true, font: "Inter", colors: "#111111" }]);
  });
});

describe("shared editing preferences", () => {
  it("go up from this computer and come back down", async () => {
    prefs = "";
    await expect(sharePreferences()).rejects.toThrow("first");
    prefs = "# Pacing\nCut tight.";
    await sharePreferences();
    prefs = "something else";
    await expect(applySharedPreferences()).resolves.toBe("# Pacing\nCut tight.");
    expect(prefs).toBe("# Pacing\nCut tight.");
  });
});
