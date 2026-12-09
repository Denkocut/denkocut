// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { fittedHeight, GROWING } from "./growText";

describe("text boxes that grow by hand", () => {
  it("fit their text plus their borders", () => {
    expect(fittedHeight({ scrollHeight: 60, offsetHeight: 44, clientHeight: 42 })).toBe(62);
  });

  it("cover every box whose style asks to grow", () => {
    expect(GROWING).toContain(".composer textarea");
    expect(GROWING).toContain(".cap-input");
  });
});
