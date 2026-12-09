// SPDX-License-Identifier: AGPL-3.0-only

import { beforeEach, describe, expect, it, vi } from "vitest";

const run = vi.fn();
vi.mock("../engine", () => ({ run: (...args: unknown[]) => run(...args) }));

const { appendSaved, lastSession, listSaved, parseEntries, readSaved } = await import("./saved");
const { buildThread } = await import("./thread");

beforeEach(() => run.mockReset());

describe("saved conversations", () => {
  it("lists them newest first as the engine gives them, with their times in ms", async () => {
    run.mockResolvedValue({
      conversations: [
        { id: "c2", title: "Captions off", created: "2026-11-28T10:00:00Z", updated: "2026-11-28T10:05:00Z", entries: 4 },
        { id: "c1", title: "", created: "2026-11-27T09:00:00Z", updated: "2026-11-27T09:00:00Z", entries: 1 },
        { title: "no id" },
      ],
    });
    const list = await listSaved("D:\\clips", "claude");
    expect(run).toHaveBeenCalledWith("conversation", { project: "D:\\clips", agent: "claude", action: "list" });
    expect(list).toEqual([
      { id: "c2", title: "Captions off", updated: Date.parse("2026-11-28T10:05:00Z"), count: 4 },
      { id: "c1", title: "", updated: Date.parse("2026-11-27T09:00:00Z"), count: 1 },
    ]);
  });

  it("reads back the entries it knows and leaves the rest out", async () => {
    run.mockResolvedValue({
      id: "c1",
      title: "",
      entries: [
        { kind: "user", text: "Tighten the intro", at: 1 },
        { kind: "step", text: "Proposed a cut", failed: false, at: 2 },
        { kind: "hologram", text: "from a newer app", at: 3 },
        { kind: "changes", ids: ["p1"], at: 4 },
        { kind: "session", session: "s-123", at: 5 },
      ],
    });
    const entries = await readSaved("D:\\clips", "claude", "c1");
    expect(entries.map((e) => e.kind)).toEqual(["user", "step", "changes", "session"]);
    expect(lastSession(entries)).toBe("s-123");
  });

  it("starts a conversation with its title, then adds to it by id", async () => {
    run.mockResolvedValue({ id: "c3", title: "Hi", created: "x", updated: "2026-11-28T10:00:00Z", entries: 1 });
    const hi = { kind: "user" as const, text: "Hi", at: 1 };
    expect(await appendSaved("D:\\clips", "claude", null, [hi], "Hi")).toBe("c3");
    expect(run).toHaveBeenLastCalledWith("conversation", { project: "D:\\clips", agent: "claude", action: "append", entries: [hi], title: "Hi" });
    await appendSaved("D:\\clips", "claude", "c3", [hi]);
    expect(run).toHaveBeenLastCalledWith("conversation", { project: "D:\\clips", agent: "claude", action: "append", id: "c3", entries: [hi] });
  });

  it("keeps the session out of the conversation people see", () => {
    const entries = parseEntries([
      { kind: "user", text: "Hi", at: 1 },
      { kind: "session", session: "s-1", at: 2 },
      { kind: "assistant", text: "Hello", at: 3 },
    ]);
    expect(buildThread(entries, () => undefined).map((i) => i.kind)).toEqual(["user", "agent"]);
    expect(lastSession([])).toBeNull();
  });
});
