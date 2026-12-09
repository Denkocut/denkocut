// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { textTurns, type ChatEntry } from "../agent";

const at = 0;

describe("textTurns", () => {
  it("keeps only the words, alternating, from the person to the agent", () => {
    const entries: ChatEntry[] = [
      { kind: "user", text: "Cut the pauses", at },
      { kind: "step", text: "Read the transcript", failed: false, at },
      { kind: "assistant", text: "Proposed 3 cuts.", at },
      { kind: "user", text: "Thanks", at },
      { kind: "assistant", text: "Anytime.", at },
    ];
    expect(textTurns(entries)).toEqual([
      { role: "user", content: "Cut the pauses" },
      { role: "assistant", content: "Proposed 3 cuts." },
      { role: "user", content: "Thanks" },
      { role: "assistant", content: "Anytime." },
    ]);
  });

  it("joins neighbouring turns and drops a leading reply and a trailing question", () => {
    const entries: ChatEntry[] = [
      { kind: "assistant", text: "Hello", at },
      { kind: "user", text: "One", at },
      { kind: "user", text: "Two", at },
      { kind: "error", text: "Couldn't reach the service", at },
      { kind: "assistant", text: "Done", at },
      { kind: "user", text: "Unanswered", at },
    ];
    expect(textTurns(entries)).toEqual([
      { role: "user", content: "One\n\nTwo" },
      { role: "assistant", content: "Done" },
    ]);
  });

  it("gives nothing when there's no complete exchange", () => {
    expect(textTurns([{ kind: "user", text: "Hi", at }])).toEqual([]);
  });
});
