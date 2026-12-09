// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { isCritical } from "./updates";

describe("isCritical", () => {
  it("is true only for latest.json's critical: true", () => {
    expect(isCritical({ version: "0.1.2", critical: true })).toBe(true);
    expect(isCritical({ version: "0.1.2" })).toBe(false);
    expect(isCritical({ version: "0.1.2", critical: "true" })).toBe(false);
  });
});
