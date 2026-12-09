// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import type { DefaultAgent } from "../lib/prefs";
import { connectedJustNow, firstStep } from "./Welcome";

const claude: DefaultAgent = { runtime: "claude-chat", model: null };

describe("connectedJustNow", () => {
  it("moves on when an agent connects on step 1", () => {
    expect(connectedJustNow(null, claude)).toBe(true);
  });

  it("moves on when the person connects again, even to the same agent", () => {
    expect(connectedJustNow(claude, { ...claude })).toBe(true);
  });

  it("waits for Continue when the agent was already connected", () => {
    expect(connectedJustNow(claude, claude)).toBe(false);
  });

  it("stays when nothing is connected", () => {
    expect(connectedJustNow(null, null)).toBe(false);
    expect(connectedJustNow(claude, null)).toBe(false);
  });

  it("stays when the saved agent is one this version doesn't know", () => {
    expect(connectedJustNow(null, { runtime: "retired-runtime", model: null })).toBe(false);
  });
});

describe("firstStep", () => {
  it("starts on step 1 when no agent is connected", () => {
    expect(firstStep(true, null)).toBe("agent");
  });

  it("picks up on step 2 when an agent was connected before the app closed", () => {
    expect(firstStep(true, claude)).toBe("videos");
  });

  it("starts on step 1 when the saved agent is one this version doesn't know", () => {
    expect(firstStep(true, { runtime: "retired-runtime", model: null })).toBe("agent");
  });

  it("shows the study while one is running", () => {
    expect(firstStep(false, claude)).toBe("study");
    expect(firstStep(false, null)).toBe("study");
  });
});
