// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { stepOf } from "./TopBar";

describe("stepOf", () => {
  it("splits a line that ends in a percent into its step and the percent", () => {
    expect(stepOf("Rendering: 42%")).toEqual({ text: "Rendering", percent: 42 });
    expect(stepOf("Running quality checks: 100%")).toEqual({ text: "Running quality checks", percent: 100 });
    expect(stepOf("Downloading clip.mp4 7%")).toEqual({ text: "Downloading clip.mp4", percent: 7 });
  });

  it("leaves other lines whole, with no percent", () => {
    expect(stepOf("Exporting YouTube 16:9 (1 of 1) ...")).toEqual({ text: "Exporting YouTube 16:9 (1 of 1) ...", percent: null });
    expect(stepOf("Downloading Parakeet: 20 of 600 MB")).toEqual({ text: "Downloading Parakeet: 20 of 600 MB", percent: null });
  });
});
