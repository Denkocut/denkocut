// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { checkName, mergeEvents, notesNote, sessionAgent, slugOf, suggestedName, terminalCommand, transcribingNote, whatOthersChanged, type ActivityEvent } from "./agents";

const claude = sessionAgent({ name: "Claude", runtime: "anthropic", area: "everything", model: "claude-opus-5-5" });

describe("slugOf", () => {
  it("makes the name the engine records changes under", () => {
    expect(slugOf("Claude, B-roll")).toBe("claude-b-roll");
    expect(slugOf("  Codex  ")).toBe("codex");
    expect(slugOf("Crème brûlée #2")).toBe("crème-brûlée-2");
    expect(slugOf("Claude - B")).toBe("claude--b");
    expect(slugOf("snake_case")).toBe("snake_case");
  });

  it("is empty when nothing in the name can be a slug", () => {
    expect(slugOf("✨ ✨")).toBe("");
  });
});

describe("checkName", () => {
  it("accepts a new name and tidies its spaces", () => {
    expect(checkName("  Claude,   captions ", [claude])).toEqual({ ok: true, name: "Claude, captions", slug: "claude-captions" });
  });

  it("asks for a name when there is none", () => {
    expect(checkName("   ", [])).toEqual({ ok: false, problem: "Add a name to continue." });
  });

  it("turns away a name another agent has, ignoring case, or one with the same slug", () => {
    const taken = { ok: false, problem: "There’s already an agent called Claude. Choose another name." };
    expect(checkName("CLAUDE", [claude])).toEqual(taken);
    expect(checkName("claude.", [claude])).toEqual(taken);
  });

  it("takes only the characters the engine allows", () => {
    expect(checkName("Claude!", [])).toEqual({ ok: false, problem: "Use letters, numbers, spaces and - _ , . only, not “!”." });
    expect(checkName("Claude, B-roll_2.0", [])).toMatchObject({ ok: true, slug: "claude-b-roll_2-0" });
  });

  it("lets an agent keep its own name when renamed", () => {
    expect(checkName("Claude", [claude], "claude")).toMatchObject({ ok: true, slug: "claude" });
  });

  it("needs a letter or number, and at most 40 characters", () => {
    expect(checkName("-_.", [])).toEqual({ ok: false, problem: "Use at least one letter or number." });
    expect(checkName("x".repeat(41), [])).toEqual({ ok: false, problem: "Use 40 characters or fewer." });
    expect(checkName("x".repeat(40), [])).toMatchObject({ ok: true });
  });
});

describe("suggestedName", () => {
  it("names the role the agent plays", () => {
    expect(suggestedName("Claude", "everything")).toBe("Editor");
    expect(suggestedName("Claude", "cuts")).toBe("Story editor");
    expect(suggestedName("Claude", "broll")).toBe("B-roll editor");
    expect(suggestedName("Codex", "color")).toBe("Colorist");
  });

  it("puts the tool in front, then a number, when another agent has the name", () => {
    const editor = { ...claude, name: "Editor", slug: "editor" };
    expect(suggestedName("Codex", "everything", [editor])).toBe("Codex editor");
    const codex = { ...claude, name: "Codex editor", slug: "codex-editor" };
    expect(suggestedName("Codex", "everything", [editor, codex])).toBe("Codex editor 2");
    expect(suggestedName("Codex", "broll", [{ ...claude, name: "B-roll editor", slug: "b-roll-editor" }])).toBe("Codex B-roll editor");
  });
});

describe("terminalCommand", () => {
  it("adds DenkoCut's MCP server to Claude Code as this agent", () => {
    expect(terminalCommand("claude-terminal", "claude-b-roll")).toBe("claude mcp add denkocut-claude-b-roll -- denkocut mcp --as agent:claude-b-roll");
  });

  it("does the same for Codex", () => {
    expect(terminalCommand("codex-terminal", "codex")).toBe("codex mcp add denkocut-codex -- denkocut mcp --as agent:codex");
  });
});

describe("mergeEvents", () => {
  const at = (revision: number, summary = `r${revision}`): ActivityEvent => ({
    revision,
    time: "2026-11-28T10:00:00Z",
    author: "agent:codex",
    kind: "proposed",
    proposal: `p${revision}`,
    summary,
    area: "cuts",
  });

  it("keeps revision order and drops repeats from an overlapping poll", () => {
    const merged = mergeEvents([at(1), at(2)], [at(2, "again"), at(4), at(3)]);
    expect(merged.map((e) => e.revision)).toEqual([1, 2, 3, 4]);
    expect(merged[1]?.summary).toBe("again");
  });

  it("returns the same list when nothing new arrived", () => {
    const known = [at(1)];
    expect(mergeEvents(known, [])).toBe(known);
  });
});

describe("whatOthersChanged", () => {
  const event = (revision: number, author: string, kind = "applied"): ActivityEvent => ({
    revision,
    time: "2026-11-30T10:00:00Z",
    author,
    kind,
    proposal: `p${revision}`,
    summary: `change ${revision}`,
    area: "cuts",
  });

  it("is nothing when only this agent changed the video", () => {
    expect(whatOthersChanged([event(1, "agent:cutter")], "agent:cutter")).toBeNull();
    expect(whatOthersChanged([], "agent:cutter")).toBeNull();
  });

  it("lists what the person and other agents did, leaving out the agent's own", () => {
    const note = whatOthersChanged([event(1, "human", "rejected"), event(2, "agent:cutter"), event(3, "agent:b-roll", "proposed")], "agent:cutter");
    expect(note).toBe(
      ["Since your last message, others changed this video:", "- The person rejected p1: change 1", "- agent:b-roll proposed p3: change 3", "Work from the edit as it is now."].join("\n"),
    );
  });

  it("keeps the latest changes and points to activity for the rest", () => {
    const many = Array.from({ length: 20 }, (_, i) => event(i + 1, "human"));
    const lines = (whatOthersChanged(many, "agent:cutter") ?? "").split("\n");
    expect(lines[1]).toBe("- …and 8 earlier changes (read `activity` for them)");
    expect(lines[2]).toBe("- The person applied p9: change 9");
    expect(lines).toHaveLength(2 + 12 + 1);
  });
});

describe("notesNote", () => {
  it("gives the notes on a conversation's first message, then only when they change", () => {
    const first = notesNote("Under 90 seconds.", undefined);
    expect(first).toContain("The video's notes (its brief");
    expect(first).toContain("<notes>\nUnder 90 seconds.\n</notes>");
    expect(notesNote("Under 90 seconds.", "Under 90 seconds.")).toBeNull();
    expect(notesNote("Under 60 seconds.", "Under 90 seconds.")).toContain("The video's notes changed");
  });

  it("says nothing when there are none, and says so when they're cleared", () => {
    expect(notesNote("", undefined)).toBeNull();
    expect(notesNote("", "")).toBeNull();
    expect(notesNote("", "Under 90 seconds.")).toBe("The video's notes were cleared.");
  });
});

describe("transcribingNote", () => {
  it("names the clips still coming, the next first, and how to wait for one", () => {
    const note = transcribingNote(["m3", "m4"]);
    expect(note).toContain("next first: m3, m4.");
    expect(note).toContain("`transcribe --media <id>` waits");
  });

  it("says nothing once every transcript is made", () => {
    expect(transcribingNote([])).toBeNull();
  });
});
