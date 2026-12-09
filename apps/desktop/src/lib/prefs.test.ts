// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from "vitest";
import { loadMode } from "./prefs";

function storage(values: Record<string, string>) {
  vi.stubGlobal("window", { localStorage: { getItem: (key: string) => values[key] ?? null, setItem: () => undefined } });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("loadMode", () => {
  it("lets agents apply as they go unless the person chose otherwise (D65)", () => {
    storage({});
    expect(loadMode()).toBe("all");
    storage({ "denkocut.agentMode.v2": "review" });
    expect(loadMode()).toBe("review");
    storage({ "denkocut.agentMode.v2": "small" });
    expect(loadMode()).toBe("small");
  });

  it("starts over from the old key, saved when agents could only propose", () => {
    storage({ "denkocut.agentMode": "review" });
    expect(loadMode()).toBe("all");
  });
});
