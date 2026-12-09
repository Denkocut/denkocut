// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { spatialOf } from "./grade";

describe("spatialOf", () => {
  it("turns the engine's spatial report into the settings the export uses", () => {
    expect(spatialOf({ vignette: { amount: 40, feather: 60, roundness: 50 }, sharpen: 50, grain: 20 })).toEqual({ vignette: { amount: 40, feather: 60, roundness: 50 }, sharpen: 0.75, grain: 6 });
  });

  it("gives a faint grain at least one code value, and nothing for none", () => {
    expect(spatialOf({ grain: 1 }).grain).toBe(1);
    expect(spatialOf({ grain: 0 }).grain).toBe(0);
    expect(spatialOf(null)).toEqual({ vignette: null, sharpen: 0, grain: 0 });
    expect(spatialOf({ vignette: { amount: 0, feather: 50, roundness: 50 }, sharpen: 400 })).toEqual({ vignette: null, sharpen: 1.5, grain: 0 });
  });
});
