// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { changeNote } from "./timeline";

const proposal = { id: "p1", summary: "", reason: "Added a 0.5 s dissolve at 0:17.80" };

describe("changeNote", () => {
  it("says how much of a transition fit, without taking back what was added", () => {
    expect(changeNote({ proposal, seconds_used: 0.47, shortened_because: "the pieces either side of the cut are too short" })).toBe(
      "Only 0.47 s of it fits: the pieces either side of the cut are too short.",
    );
  });

  it("says nothing when the edit did just what it says", () => {
    expect(changeNote({ proposal })).toBeUndefined();
  });
});
