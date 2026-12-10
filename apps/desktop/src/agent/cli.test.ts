import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import claudeLines from "./cli-fixtures/claude.jsonl?raw";
import codexLines from "./cli-fixtures/codex.jsonl?raw";
import { claudeAdapter, cliSession, codexAdapter, detectCliAgent, exitMessage, forgetCliSession, madeIn, proposalIdsIn, runCliAgent, stepLabel, STOPPED, stopCliAgent, summarizeSteps, type Adapter } from "./cli";
import type { ConvEntry } from "./thread";

const lines = (text: string): unknown[] =>
  text
    .split(/\r?\n/)
    .filter(Boolean)
    .map((l) => JSON.parse(l) as unknown);

const ok = { type: "exit", code: 0, stopped: false, blocked: false, stderr: "" } as const;

function harness(make: (sink: { entry: (e: ConvEntry) => void; text: (t: string) => void; working: (l: string | null) => void }) => Adapter) {
  const entries: ConvEntry[] = [];
  const texts: string[] = [];
  const working: (string | null)[] = [];
  const adapter = make({ entry: (e) => entries.push(e), text: (t) => texts.push(t), working: (l) => working.push(l) });
  // Entries without their times, which change from run to run.
  const shown = () => entries.map(({ at: _at, ...rest }) => rest);
  return { adapter, entries, texts, working, shown };
}

describe("Claude Code's stream-json", () => {
  it("becomes replies, one step per tool call and a changes line", () => {
    const h = harness((s) => claudeAdapter(s));
    for (const event of lines(claudeLines)) h.adapter.handle(event);
    const result = h.adapter.finish(ok);
    expect(h.shown()).toEqual([
      { kind: "assistant", text: "I'll read the transcript first." },
      { kind: "step", text: "Read the transcript", failed: false },
      { kind: "step", text: "Proposed a cut", failed: false },
      { kind: "step", text: "Proposed a cut", failed: true, detail: "no word m9.w1" },
      { kind: "assistant", text: "I proposed cutting one filler word." },
      { kind: "changes", ids: ["p7"] },
    ]);
    expect(result).toEqual({ outcome: "done", sessionId: "3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11", costUsd: 0.0123, tokens: 1540 });
  });

  it("streams the reply as it's written, then hands it over", () => {
    const h = harness((s) => claudeAdapter(s));
    for (const event of lines(claudeLines).slice(0, 7)) h.adapter.handle(event);
    expect(h.texts).toEqual(["I'll read the ", "I'll read the transcript first.", ""]);
    expect(h.working).toContain("Thinking");
  });

  it("shows what it's doing during a tool call", () => {
    const h = harness((s) => claudeAdapter(s));
    for (const event of lines(claudeLines).slice(0, 9)) h.adapter.handle(event);
    expect(h.working[h.working.length - 1]).toBe("Reading the transcript");
  });

  it("keeps a reply cut off by Stop, then says it stopped", () => {
    const h = harness((s) => claudeAdapter(s));
    for (const event of lines(claudeLines).slice(0, 4)) h.adapter.handle(event);
    const result = h.adapter.finish({ ...ok, code: 1, stopped: true });
    expect(h.shown()).toEqual([
      { kind: "assistant", text: "I'll read the" },
      { kind: "stopped", text: STOPPED },
    ]);
    expect(result.outcome).toBe("stopped");
    expect(result.sessionId).toBe("3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11");
  });

  it("reports an error result once, not again on the exit", () => {
    const h = harness((s) => claudeAdapter(s, "3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11"));
    h.adapter.handle({ type: "result", subtype: "error_max_turns", session_id: "3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11", is_error: true, num_turns: 10, total_cost_usd: 0, permission_denials: [], errors: ["max turns"] });
    const result = h.adapter.finish({ ...ok, code: 1 });
    expect(h.shown()).toEqual([{ kind: "error", text: "Stopped after too many steps. Ask again to continue." }]);
    expect(result.outcome).toBe("failed");
  });

  it("says which tools it asked for and didn't get", () => {
    const h = harness((s) => claudeAdapter(s));
    h.adapter.handle({ type: "result", subtype: "success", is_error: false, result: "Done.", permission_denials: [{ tool_name: "Bash", tool_use_id: "t", tool_input: {} }] });
    expect(h.shown()).toEqual([
      { kind: "note", text: "Claude Code asked to use Bash, which Chat here doesn't allow. It only has DenkoCut's tools." },
      { kind: "assistant", text: "Done." },
    ]);
  });

  it("says so when DenkoCut's tools didn't start", () => {
    const h = harness((s) => claudeAdapter(s));
    h.adapter.handle({ type: "system", subtype: "init", session_id: "3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11", tools: [], mcp_servers: [{ name: "denkocut", status: "failed" }] });
    expect(h.entries[0]?.kind).toBe("error");
  });

  it("ignores subagents, unknown events and lines that aren't events", () => {
    const h = harness((s) => claudeAdapter(s));
    h.adapter.handle({ type: "assistant", parent_tool_use_id: "toolu_9", message: { content: [{ type: "text", text: "inner" }] } });
    h.adapter.handle({ type: "rate_limit_event", whatever: true });
    h.adapter.handle({ type: "system", subtype: "compact_boundary" });
    h.adapter.handle("not an event");
    h.adapter.handle(null);
    expect(h.entries).toEqual([]);
  });

  it("turns a stopped-by-the-check run into its message alone", () => {
    const h = harness((s) => claudeAdapter(s));
    h.adapter.blocked("Claude Code offered tools besides DenkoCut's (Bash), so it was stopped before it did anything.");
    const result = h.adapter.finish({ ...ok, code: 1, blocked: true });
    expect(h.shown()).toEqual([{ kind: "error", text: "Claude Code offered tools besides DenkoCut's (Bash), so it was stopped before it did anything." }]);
    expect(result.outcome).toBe("failed");
  });
});

describe("Codex's exec --json", () => {
  it("becomes replies, one step per tool call and a changes line", () => {
    const h = harness((s) => codexAdapter(s));
    for (const event of lines(codexLines)) h.adapter.handle(event);
    const result = h.adapter.finish(ok);
    expect(h.shown()).toEqual([
      { kind: "step", text: "Read the transcript", failed: false },
      { kind: "step", text: "Looked for pauses, filler words and retakes", failed: false },
      { kind: "step", text: "Proposed a cut", failed: true, detail: "tool call failed: no word m9.w1" },
      { kind: "assistant", text: "I proposed removing two long pauses." },
      { kind: "changes", ids: ["p8", "p9"] },
    ]);
    expect(result).toEqual({ outcome: "done", sessionId: "0199a213-81c0-7800-8aa1-bbab2a035a53", costUsd: null, tokens: 24885 });
  });

  it("shows a failed turn, and an exit with nothing said gets the last error", () => {
    const failed = harness((s) => codexAdapter(s));
    failed.adapter.handle({ type: "turn.failed", error: { message: "stream disconnected" } });
    failed.adapter.finish({ ...ok, code: 1 });
    expect(failed.shown()).toEqual([{ kind: "error", text: "Codex stopped with an error: stream disconnected" }]);

    const silent = harness((s) => codexAdapter(s));
    silent.adapter.handle({ type: "error", message: "Reconnecting... 1/5" });
    silent.adapter.finish({ ...ok, code: 1, stderr: "" });
    expect(silent.shown()).toEqual([{ kind: "error", text: "Codex stopped with an error: Reconnecting... 1/5" }]);
  });
});

describe("stepLabel", () => {
  it("says made once the change landed, proposed while it waits", () => {
    const result = (status: string) => JSON.stringify({ proposal: { id: "p4", status }, planned_duration: 12 });
    expect(madeIn("cut", result("applied"))).toBe(true);
    expect(madeIn("cut", result("proposed"))).toBe(false);
    expect(madeIn("status", result("applied"))).toBe(false);
    expect(madeIn("cut", "Error: no word m9.w1")).toBe(false);
    expect(stepLabel("cut", true)).toBe("Made a cut");
    expect(stepLabel("cut")).toBe("Proposed a cut");
    expect(stepLabel("status", true)).toBe("Checked the project");
  });
});

describe("summarizeSteps", () => {
  const done = (...texts: string[]) => texts.map((text) => ({ text, failed: false }));

  it("tells a long stretch of work in a few lines", () => {
    const steps = done(
      "Checked the project",
      "Read the transcript",
      "Checked the changes waiting for review",
      "Looked for pauses, filler words and retakes",
      "Read the transcript",
      "Ran the quality checks",
      "Rejected changes",
      "Proposed a cut",
      "Proposed a cut",
      "Proposed a cut",
      "Proposed a cut",
      "Read the timeline",
      "Proposed caption settings",
    );
    expect(summarizeSteps(steps).map((s) => s.text)).toEqual([
      "Looked over the project",
      "Looked for pauses, filler words and retakes",
      "Ran the quality checks",
      "Rejected changes",
      "Proposed 4 cuts and caption settings",
    ]);
  });

  it("tells the changes that landed apart from those that wait", () => {
    const steps = done("Made a cut", "Read the transcript", "Made a cut", "Changed caption settings", "Proposed a graphic");
    expect(summarizeSteps(steps).map((s) => s.text)).toEqual(["Made 2 cuts and changed caption settings", "Read the transcript", "Proposed a graphic"]);
  });

  it("keeps a single look as it was, counts repeats and keeps what didn't work apart", () => {
    const steps = [...done("Read the transcript", "Undid a change", "Undid a change", "Used something new", "Used something new"), { text: "Proposed a cut", failed: true }, ...done("Proposed a cut")];
    expect(summarizeSteps(steps)).toEqual([
      { text: "Read the transcript", failed: false },
      { text: "Undid 2 changes", failed: false },
      { text: "Used something new", failed: false },
      { text: "Proposed a cut", failed: true },
      { text: "Proposed a cut", failed: false },
    ]);
  });
});

describe("proposalIdsIn", () => {
  it("finds the proposal a command made", () => {
    expect(proposalIdsIn("cut", JSON.stringify({ proposal: { id: "p3" }, planned_duration: 4 }))).toEqual(["p3"]);
  });
  it("finds the clean-up's proposals, but not the ones the list command lists", () => {
    const many = JSON.stringify({ proposals: [{ id: "p1" }, { id: "p2" }] });
    expect(proposalIdsIn("clean", many)).toEqual(["p1", "p2"]);
    expect(proposalIdsIn("proposals", many)).toEqual([]);
  });
  it("ignores text that isn't JSON", () => {
    expect(proposalIdsIn("transcript", "m1.w1 So")).toEqual([]);
  });
});

describe("exitMessage", () => {
  it("names the fix for the usual failures", () => {
    expect(exitMessage("claude", 1, "error: unknown option '--permission-prompts'", null)).toContain("claude update");
    expect(exitMessage("codex", 1, "error: unexpected argument '--foo'", null)).toContain("chatgpt.com/codex/install");
    expect(exitMessage("claude", 1, "Invalid API key · Please run /login", null)).toContain("isn't signed in");
    expect(exitMessage("codex", 1, "", "You've hit your usage limit.")).toContain("usage limit");
    expect(exitMessage("codex", null, "", null)).toBe("Codex stopped unexpectedly.");
  });
});

describe("runCliAgent in the browser preview", () => {
  // Loaded once up front, so runCliAgent's own import of it resolves at once under fake timers.
  beforeAll(async () => {
    await import("../dev/mock-cli");
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  function stubWindow(search = "") {
    vi.useFakeTimers();
    vi.stubGlobal("window", { setTimeout, clearTimeout, location: { search } });
  }

  async function drain<T>(promise: Promise<T>): Promise<T> {
    let done = false;
    void promise.then(
      () => (done = true),
      () => (done = true),
    );
    // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- set by the promise callbacks above while the loop awaits, which TypeScript does not follow
    for (let i = 0; i < 200 && !done; i++) await vi.advanceTimersByTimeAsync(250);
    return promise;
  }

  const agent = { slug: "claude", runtime: "claude-chat" as const, model: null, project: "C:\\Videos\\demo", conversation: "c1" };

  it("streams a session, keeps its id and resumes it with the next message", async () => {
    stubWindow();
    const entries: ConvEntry[] = [];
    const result = await drain(runCliAgent(agent, "Make the cold open shorter", (e) => entries.push(e)));
    expect(result.outcome).toBe("done");
    expect(entries[0]).toMatchObject({ kind: "user", text: "Make the cold open shorter" });
    expect(entries.some((e) => e.kind === "changes")).toBe(true);
    expect(cliSession(agent)).toBe("3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11");

    const second = await drain(runCliAgent(agent, "And the ending", () => undefined));
    expect(second.outcome).toBe("done");
    expect(second.sessionId).toBe("3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11");
    forgetCliSession(agent);
    expect(cliSession(agent)).toBeNull();
  });

  it("stops a run", async () => {
    stubWindow();
    const entries: ConvEntry[] = [];
    const run = runCliAgent({ ...agent, conversation: "c2" }, "Tighten it", (e) => entries.push(e));
    await vi.advanceTimersByTimeAsync(700);
    stopCliAgent(agent);
    expect((await drain(run)).outcome).toBe("stopped");
    expect(entries[entries.length - 1]).toMatchObject({ kind: "stopped" });
  });

  it("detects both CLIs", async () => {
    stubWindow("?cli=missing");
    expect(await drain(detectCliAgent("codex-chat"))).toMatchObject({ found: false, ready: false });
  });
});
