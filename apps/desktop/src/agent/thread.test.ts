// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { buildFeed, buildThread, changesLine, conversationTitle, dayLabel, duration, refusalReply, stepsLabel, type ConvEntry, type ProposalStatus } from "./thread";

const NOW = new Date(2026, 10, 28, 15, 0).getTime();
const YESTERDAY = new Date(2026, 10, 27, 18, 30).getTime();
const at = (minutes: number) => NOW - 60 * 60_000 + minutes * 60_000;
const none = () => undefined;

describe("changesLine", () => {
  it("counts what still waits", () => {
    expect(changesLine(["proposed", "proposed", "proposed"])).toEqual({ text: "3 changes, 3 waiting for review", waiting: 3 });
    expect(changesLine(["applied", "proposed"]).text).toBe("2 changes, 1 waiting for review");
  });

  it("treats a status not loaded yet as waiting", () => {
    expect(changesLine([undefined]).text).toBe("1 change, 1 waiting for review");
  });

  it("says made once every change is on the timeline", () => {
    expect(changesLine(["applied"]).text).toBe("Made 1 change");
    expect(changesLine(["applied", "applied", "applied"]).text).toBe("Made 3 changes");
  });

  it("says how many are still in the edit once some were undone", () => {
    const mixed: ProposalStatus[] = ["applied", "undone"];
    expect(changesLine(mixed)).toEqual({ text: "2 changes, 1 in the edit", waiting: 0 });
    expect(changesLine(["rejected"]).text).toBe("1 change, none in the edit");
  });
});

describe("duration", () => {
  it("reads like a status line: seconds, then minutes, then hours", () => {
    expect(duration(400)).toBe("1s");
    expect(duration(12_400)).toBe("12s");
    expect(duration(65_000)).toBe("1m 5s");
    expect(duration(120_000)).toBe("2m");
    expect(duration(3_725_000)).toBe("1h 2m");
  });
});

describe("dayLabel", () => {
  it("names today and yesterday, then dates", () => {
    expect(dayLabel(at(5), NOW)).toBe("Today");
    expect(dayLabel(YESTERDAY, NOW)).toBe("Yesterday");
    expect(dayLabel(new Date(2026, 10, 21, 9).getTime(), NOW, "en-US")).toBe("Nov 21");
    expect(dayLabel(new Date(2025, 10, 21, 9).getTime(), NOW, "en-US")).toBe("Nov 21, 2025");
  });
});

describe("buildThread", () => {
  it("folds consecutive tool calls into one steps group", () => {
    const entries: ConvEntry[] = [
      { kind: "user", text: "Tighten it", at: at(0) },
      { kind: "step", text: "Checked the project", failed: false, at: at(1) },
      { kind: "step", text: "Read the transcript", failed: false, at: at(1) },
      { kind: "assistant", text: "Now cleaning up.", at: at(2) },
      { kind: "step", text: "Looked for pauses", failed: true, at: at(3) },
    ];
    const items = buildThread(entries, none);
    expect(items.map((i) => i.kind)).toEqual(["user", "steps", "agent", "steps"]);
    const groups = items.filter((i) => i.kind === "steps");
    expect(groups.map((g) => g.steps.length)).toEqual([2, 1]);
    // Each stretch of work runs from the entry before it to its last step.
    expect(groups.map((g) => [g.from, g.to])).toEqual([
      [at(0), at(1)],
      [at(2), at(3)],
    ]);
    expect(groups[1]?.kind === "steps" && groups[1].steps[0]?.failed).toBe(true);
  });

  it("marks everything before the latest message as old", () => {
    const entries: ConvEntry[] = [
      { kind: "user", text: "One", at: at(0) },
      { kind: "step", text: "Checked the project", failed: false, at: at(1) },
      { kind: "assistant", text: "Reply one", at: at(2) },
      { kind: "user", text: "Two", at: at(3) },
      { kind: "assistant", text: "Reply two", at: at(4) },
    ];
    const old = buildThread(entries, none)
      .map((i) => ("old" in i ? i.old : null))
      .filter((old) => old !== null);
    expect(old).toEqual([true, true, true, false, false]);
  });

  it("keeps a changes line current with the proposals' statuses", () => {
    const entries: ConvEntry[] = [
      { kind: "user", text: "Cut pauses", at: at(0) },
      { kind: "changes", ids: ["p1", "p2", "p3"], at: at(1) },
    ];
    const statuses: Record<string, ProposalStatus> = { p1: "applied", p2: "proposed", p3: "proposed" };
    const line = buildThread(entries, (id) => statuses[id]).find((i) => i.kind === "changes");
    expect(line).toMatchObject({ text: "3 changes, 2 waiting for review", waiting: 2, ids: ["p1", "p2", "p3"] });
  });

  it("gives every item a key that stays put as entries are added", () => {
    const entries: ConvEntry[] = [
      { kind: "user", text: "One", at: at(0) },
      { kind: "step", text: "Checked", failed: false, at: at(1) },
    ];
    const before = buildThread(entries, none).map((i) => i.key);
    const after = buildThread([...entries, { kind: "step", text: "Read", failed: false, at: at(2) }, { kind: "stopped", text: "Stopped.", at: at(3) }], none).map((i) => i.key);
    expect(after.slice(0, before.length)).toEqual(before);
    expect(new Set(after).size).toBe(after.length);
  });
});

describe("chat names", () => {
  it("names a chat by its first message", () => {
    expect(conversationTitle([])).toBe("New chat");
    expect(conversationTitle([{ kind: "user", text: "  Make it\nshorter  ", at: at(0) }])).toBe("Make it shorter");
    const long = "Tighten this into a punchy video: cut pauses, filler words and repeated takes, then add captions";
    const title = conversationTitle([{ kind: "user", text: long, at: at(0) }]);
    expect(title.length).toBeLessThanOrEqual(60);
    expect(title.endsWith("…")).toBe(true);
  });

  it("labels steps with the right plural", () => {
    expect(stepsLabel(1)).toBe("1 step");
    expect(stepsLabel(4)).toBe("4 steps");
  });
});

describe("refusalReply", () => {
  it("turns the engine's area refusal into the agent speaking calmly", () => {
    expect(refusalReply("Claude, B-roll works on B-roll only. This change is a captions change. Ask a captions agent, or change its area.", "broll")).toBe(
      "That’s outside my area. I only propose changes to B-roll, so I’ve left it for you or another agent.",
    );
  });

  it("says so when the agent is paused", () => {
    expect(refusalReply("Codex is paused. Resume it to let it propose changes.", "cuts")).toBe("I’m paused, so I didn’t propose that. Resume me from the ⋯ menu to carry on.");
  });

  it("leaves every other error alone", () => {
    expect(refusalReply("No word m1.w400 in m1.", "cuts")).toBeNull();
  });
});

describe("buildFeed", () => {
  const event = (revision: number, time: number, kind: string, author = "agent:codex", proposal: string | null = `p${revision}`) => ({
    revision,
    time: new Date(time).toISOString(),
    author,
    kind,
    proposal,
    summary: `Cut ${proposal ?? revision}`,
    area: "cuts",
  });

  it("names the day only before today, and links proposals", () => {
    const feed = buildFeed([event(1, YESTERDAY, "proposed"), event(2, at(5), "proposed")], "agent:codex", NOW, "en-US");
    expect(feed.map((i) => i.text)).toEqual(["Cut p1", "Cut p2"]);
    expect(feed[0]).toMatchObject({ proposal: "p1", by: "agent", time: "Yesterday, 6:30 PM" });
    expect(feed[1]?.time).not.toContain(",");
  });

  it("keeps only this agent's events and decisions about its proposals", () => {
    const feed = buildFeed(
      [
        event(1, at(1), "proposed"),
        event(2, at(2), "proposed", "agent:claude"),
        event(3, at(3), "applied", "human", "p1"),
        event(4, at(4), "rejected", "human", "p2"),
      ],
      "agent:codex",
      NOW,
      "en-US",
    );
    expect(feed.map((i) => [i.text, i.by])).toEqual([
      ["Cut p1", "agent"],
      ["You accepted: Cut p1", "you"],
    ]);
  });
});
