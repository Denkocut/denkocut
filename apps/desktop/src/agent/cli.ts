// Turns the JSON lines Claude Code or Codex prints (src-tauri/src/agents_cli.rs)
// into the same conversation entries the built-in agent makes. Every line is
// validated before use; anything unknown is skipped. Only DenkoCut's own tools
// ever reach this point: the desktop side stops a run that's offered or tries
// any other tool.

import { Channel, invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import { inTauri } from "../lib/bridge";
import { onMac } from "../ui/keys";
import type { AgentMode } from "../lib/prefs";
import type { Agent, Area } from "./agents";
import type { ConvEntry } from "./thread";

export type CliRuntime = "claude" | "codex";

export interface CliAgent extends Pick<Agent, "slug" | "runtime" | "model"> {
  /** Everything when left out. */
  area?: Area;
  project: string;
  /** Each conversation is its own CLI session. */
  conversation?: string;
}

export interface CliRunHooks {
  /** "" once it's done (it then arrives as an entry). */
  onText?: (text: string) => void;
  onWorking?: (label: string | null) => void;
  /** Sent before the message, not shown in the chat. */
  note?: string | null;
  /** Without it, its changes wait for review. */
  mode?: AgentMode;
}

export interface CliRunResult {
  outcome: "done" | "failed" | "stopped";
  sessionId: string | null;
  /** Claude Code's own estimate, in dollars (on a subscription it isn't billed). */
  costUsd: number | null;
  tokens: number | null;
}

export const CliDetectionSchema = z.object({
  found: z.boolean(),
  version: z.string().nullable(),
  /** Only what a documented, non-spending command says; null when it can't tell. */
  signed_in: z.boolean().nullable(),
  /** Found, new enough, and not known to be signed out. */
  ready: z.boolean(),
  path: z.string().nullable(),
  message: z.string(),
});
export type CliDetection = z.infer<typeof CliDetectionSchema>;

export function cliRuntimeOf(runtime: CliRuntime | Agent["runtime"]): CliRuntime {
  return runtime.startsWith("codex") ? "codex" : "claude";
}

const NAMES: Record<CliRuntime, string> = { claude: "Claude Code", codex: "Codex" };

export const STOPPED = "Stopped. What it changed before you stopped it is in Changes.";

export const RunMessageSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("event"), event: z.object({ type: z.string() }).loose() }),
  z.object({ type: z.literal("blocked"), message: z.string() }),
  z.object({ type: z.literal("exit"), code: z.number().int().nullable(), stopped: z.boolean(), blocked: z.boolean(), stderr: z.string() }),
]);
export type RunMessage = z.infer<typeof RunMessageSchema>;

/** A change that waits for review is "Proposed"; one that landed reads as done (MADE). */
const LABELS: Record<string, [done: string, working: string]> = {
  status: ["Checked the project", "Checking the project"],
  transcript: ["Read the transcript", "Reading the transcript"],
  timeline: ["Read the timeline", "Reading the timeline"],
  moments: ["Looked through the footage", "Looking through the footage"],
  proposals: ["Checked the changes waiting for review", "Checking the changes waiting for review"],
  analyze: ["Looked for pauses, filler words and retakes", "Looking for pauses, filler words and retakes"],
  clean: ["Looked for pauses, filler words and retakes", "Looking for pauses, filler words and retakes"],
  cut: ["Proposed a cut", "Cutting"],
  restore: ["Proposed bringing words back", "Bringing words back"],
  clip: ["Proposed a clip change", "Changing a clip"],
  captions: ["Proposed caption settings", "Changing caption settings"],
  "caption-text": ["Proposed a caption fix", "Fixing a caption"],
  place: ["Proposed placing a clip", "Placing a clip"],
  graphic: ["Proposed a graphic", "Adding a graphic"],
  grade: ["Proposed a color grade", "Grading color"],
  apply: ["Applied changes", "Applying changes"],
  reject: ["Rejected changes", "Rejecting changes"],
  undo: ["Undid a change", "Undoing a change"],
  redo: ["Redid a change", "Redoing a change"],
  render: ["Made a preview", "Making a preview"],
  export: ["Exported the video", "Exporting the video"],
  check: ["Ran the quality checks", "Running the quality checks"],
  shots: ["Looked at the shots", "Looking at the shots"],
};

/** From Claude Code's name (mcp__denkocut__cut); null for anything else. */
export function denkocutTool(name: string): string | null {
  return name.startsWith("mcp__denkocut__") ? name.slice("mcp__denkocut__".length) : null;
}

/** Once and {n} times, for "Made 4 cuts and changed caption settings". */
const MADE: Record<string, [one: string, many: string]> = {
  cut: ["made a cut", "made {n} cuts"],
  restore: ["brought words back", "brought words back in {n} places"],
  clip: ["changed a clip", "changed {n} clips"],
  captions: ["changed caption settings", "changed caption settings"],
  "caption-text": ["fixed a caption", "fixed {n} captions"],
  place: ["placed a clip", "placed {n} clips"],
  graphic: ["added a graphic", "added {n} graphics"],
  grade: ["graded color", "graded color in {n} places"],
};

function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function stepLabel(tool: string, made = false): string {
  const done = made ? MADE[tool]?.[0] : undefined;
  return done ? capitalized(done) : (LABELS[tool]?.[0] ?? `Used ${tool}`);
}

export function workingLabel(tool: string): string {
  return LABELS[tool]?.[1] ?? `Using ${tool}`;
}

/** Together they read as one line. */
const LOOKS = new Set(["status", "transcript", "timeline", "proposals", "shots"]);
/** Once and {n} times, for "Proposed 4 cuts and caption settings". */
const PROPOSES: Record<string, [one: string, many: string]> = {
  cut: ["a cut", "{n} cuts"],
  restore: ["bringing words back", "bringing words back in {n} places"],
  clip: ["a clip change", "{n} clip changes"],
  captions: ["caption settings", "caption settings"],
  "caption-text": ["a caption fix", "{n} caption fixes"],
  place: ["placing a clip", "placing {n} clips"],
  graphic: ["a graphic", "{n} graphics"],
  grade: ["a color grade", "{n} color grades"],
};
const REPEATS: Record<string, [one: string, many: string]> = {
  undo: ["Undid a change", "Undid {n} changes"],
  redo: ["Redid a change", "Redid {n} changes"],
  render: ["Made a preview", "Made {n} previews"],
};
const TOOL_OF = new Map(Object.entries(LABELS).map(([tool, [done]]) => [done, tool]));
const MADE_OF = new Map(Object.entries(MADE).map(([tool, [one]]) => [capitalized(one), tool]));
const AND = new Intl.ListFormat("en", { type: "conjunction" });

function times([one, many]: [string, string], n: number): string {
  return n === 1 ? one : many.replace("{n}", String(n));
}

/**
 * A step that didn't work keeps its own line; lines keep the order they first
 * happened in. Works from the labels, so saved chats read the same way.
 */
export function summarizeSteps(steps: readonly { text: string; failed: boolean }[]): { text: string; failed: boolean }[] {
  const lines: { key: string; failed: boolean; text: () => string }[] = [];
  const counts = new Map<string, number>();
  const looked = new Set<string>();
  const proposed = new Map<string, number>();
  const made = new Map<string, number>();
  const line = (key: string, failed: boolean, text: () => string) => {
    if (!lines.some((l) => l.key === key)) lines.push({ key, failed, text });
  };
  for (const step of steps) {
    const madeBy = step.failed ? undefined : MADE_OF.get(step.text);
    const tool = TOOL_OF.get(step.text) ?? "";
    if (madeBy) {
      made.set(madeBy, (made.get(madeBy) ?? 0) + 1);
      line("made", false, () => capitalized(AND.format([...made].map(([t, n]) => times(MADE[t] ?? ["", ""], n)))));
    } else if (!step.failed && LOOKS.has(tool)) {
      looked.add(step.text);
      line("look", false, () => (looked.size === 1 ? step.text : "Looked over the project"));
    } else if (!step.failed && PROPOSES[tool]) {
      proposed.set(tool, (proposed.get(tool) ?? 0) + 1);
      line("propose", false, () => `Proposed ${AND.format([...proposed].map(([t, n]) => times(PROPOSES[t] ?? ["", ""], n)))}`);
    } else {
      const key = `${step.failed ? "failed" : "done"}:${step.text}`;
      counts.set(key, (counts.get(key) ?? 0) + 1);
      const repeat = REPEATS[tool];
      line(key, step.failed, () => {
        const n = counts.get(key) ?? 1;
        if (n > 1 && repeat) return times(repeat, n);
        const noun = PROPOSES[tool];
        return n > 1 && noun ? `Proposed ${times(noun, n)}` : step.text;
      });
    }
  }
  return lines.map((l) => ({ text: l.text(), failed: l.failed }));
}

/** Others, like `proposals`, list existing ones. */
const MAKES_MANY = new Set(["analyze", "clean"]);

const OneProposal = z.object({ proposal: z.object({ id: z.string() }).loose() }).loose();
const ManyProposals = z.object({ proposals: z.array(z.object({ id: z.string() }).loose()) }).loose();

const AppliedProposal = z.object({ proposal: z.object({ status: z.literal("applied") }).loose() }).loose();

export function madeIn(tool: string, text: string): boolean {
  if (!MADE[tool]) return false;
  try {
    return AppliedProposal.safeParse(JSON.parse(text)).success;
  } catch {
    return false;
  }
}

export function proposalIdsIn(tool: string, text: string): string[] {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return [];
  }
  const ids: string[] = [];
  const one = OneProposal.safeParse(value);
  if (one.success) ids.push(one.data.proposal.id);
  if (MAKES_MANY.has(tool)) {
    const many = ManyProposals.safeParse(value);
    if (many.success) ids.push(...many.data.proposals.map((p) => p.id));
  }
  return ids;
}

/** The engine's error as the MCP server words it ("Error: …\ncode: not_found"), without the code line. */
function errorDetail(text: string): string {
  return text
    .replace(/^Error:\s*/, "")
    .replace(/\s*\n\s*code:\s*\w+\s*$/, "")
    .trim();
}

interface Sink {
  entry: (entry: ConvEntry) => void;
  text: (text: string) => void;
  working: (label: string | null) => void;
}

/** `finish` adds the last entries when the run exits. */
export interface Adapter {
  handle: (event: unknown) => void;
  blocked: (message: string) => void;
  finish: (exit: Extract<RunMessage, { type: "exit" }>) => CliRunResult;
  readonly sessionId: string | null;
}

class RunState {
  sessionId: string | null;
  live = "";
  replied = false;
  /** An error was already shown, so a failed exit doesn't add another. */
  reported = false;
  ids: string[] = [];
  costUsd: number | null = null;
  tokens: number | null = null;
  lastError: string | null = null;

  constructor(
    readonly runtime: CliRuntime,
    readonly sink: Sink,
    sessionId: string | null,
  ) {
    this.sessionId = sessionId;
  }

  now(): number {
    return Date.now();
  }

  setLive(text: string): void {
    if (this.live === "" && text !== "") this.sink.working(null);
    this.live = text;
    this.sink.text(text);
  }

  reply(text: string): void {
    this.live = "";
    this.sink.text("");
    const trimmed = text.trim();
    if (!trimmed) return;
    this.replied = true;
    this.sink.entry({ kind: "assistant", text: trimmed, at: this.now() });
  }

  step(tool: string, failed: boolean, text: string): void {
    this.sink.working(null);
    if (failed) {
      this.sink.entry({ kind: "step", text: stepLabel(tool), failed: true, at: this.now(), detail: errorDetail(text) || `${stepLabel(tool)} failed.` });
      return;
    }
    this.sink.entry({ kind: "step", text: stepLabel(tool, madeIn(tool, text)), failed: false, at: this.now() });
    for (const id of proposalIdsIn(tool, text)) {
      if (!this.ids.includes(id)) this.ids.push(id);
    }
  }

  error(text: string): void {
    this.reported = true;
    this.sink.entry({ kind: "error", text, at: this.now() });
  }

  note(text: string): void {
    this.sink.entry({ kind: "note", text, at: this.now() });
  }

  finish(exit: Extract<RunMessage, { type: "exit" }>): CliRunResult {
    this.sink.working(null);
    // A reply cut off by Stop still shows what was written.
    if (this.live.trim()) this.reply(this.live);
    this.sink.text("");
    let outcome: CliRunResult["outcome"];
    if (exit.stopped) {
      outcome = "stopped";
      this.sink.entry({ kind: "stopped", text: STOPPED, at: this.now() });
    } else if (exit.blocked || this.reported) {
      outcome = "failed";
    } else if (exit.code !== 0) {
      outcome = "failed";
      this.error(exitMessage(this.runtime, exit.code, exit.stderr, this.lastError));
    } else {
      outcome = "done";
    }
    if (this.ids.length > 0) this.sink.entry({ kind: "changes", ids: [...this.ids], at: this.now() });
    return { outcome, sessionId: this.sessionId, costUsd: this.costUsd, tokens: this.tokens };
  }
}

// From code.claude.com/docs/en/setup and github.com/openai/codex: the Claude app's download doesn't install a
// claude command, and OpenAI's own installers need no Node, unlike npm's.
export const INSTALL: Record<CliRuntime, { command: string; signIn: string }> = {
  claude: { command: onMac ? "curl -fsSL https://claude.ai/install.sh | bash" : "irm https://claude.ai/install.ps1 | iex", signIn: "claude" },
  codex: { command: onMac ? "curl -fsSL https://chatgpt.com/codex/install.sh | sh" : "irm https://chatgpt.com/codex/install.ps1 | iex", signIn: "codex login" },
};

export function exitMessage(runtime: CliRuntime, code: number | null, stderr: string, lastError: string | null): string {
  const name = NAMES[runtime];
  const text = `${stderr}\n${lastError ?? ""}`;
  if (/unknown option|unexpected argument|unrecognized|wasn't expected/i.test(text)) {
    const update = runtime === "claude" ? "claude update" : INSTALL.codex.command;
    return `This version of ${name} doesn't know an option Chat here needs. Run ${update} in a terminal, then try again.`;
  }
  if (/not logged in|log in|login|sign in|authenticat|unauthori[sz]ed|401/i.test(text)) {
    const login = runtime === "claude" ? "Run claude in a terminal and sign in" : "Run codex login in a terminal";
    return `${name} isn't signed in. ${login}, then try again.`;
  }
  if (/rate limit|usage limit|429|quota/i.test(text)) {
    return `${name} hit its usage limit. Try again later.`;
  }
  const detail = lastError ?? stderr.split(/\r?\n/).map((l) => l.trim()).filter(Boolean).pop() ?? null;
  if (detail) return `${name} stopped with an error: ${detail}`;
  return code === null ? `${name} stopped unexpectedly.` : `${name} stopped unexpectedly (exit code ${code}).`;
}

const TextBlock = z.object({ type: z.literal("text"), text: z.string() });
const ToolUseBlock = z.object({ type: z.literal("tool_use"), id: z.string(), name: z.string() });
const TextPart = z.object({ type: z.string(), text: z.string().optional() }).loose();
const ToolResultBlock = z.object({
  type: z.literal("tool_result"),
  tool_use_id: z.string(),
  content: z.union([z.string(), z.array(TextPart)]).nullish(),
  is_error: z.boolean().nullish(),
});

const ClaudeInit = z.object({
  type: z.literal("system"),
  subtype: z.literal("init"),
  session_id: z.string(),
  mcp_servers: z.array(z.object({ name: z.string(), status: z.string() }).loose()).default([]),
});
const ClaudeRetry = z.object({ type: z.literal("system"), subtype: z.literal("api_retry"), attempt: z.number().optional() });
const ClaudeAssistant = z.object({
  type: z.literal("assistant"),
  parent_tool_use_id: z.string().nullish(),
  message: z.object({ id: z.string().optional(), content: z.array(z.unknown()) }),
});
const ClaudeUser = z.object({
  type: z.literal("user"),
  parent_tool_use_id: z.string().nullish(),
  message: z.object({ content: z.union([z.string(), z.array(z.unknown())]) }),
});
const ClaudeStream = z.object({
  type: z.literal("stream_event"),
  parent_tool_use_id: z.string().nullish(),
  event: z.discriminatedUnion("type", [
    z.object({ type: z.literal("content_block_start"), content_block: z.object({ type: z.string(), name: z.string().optional() }).loose() }),
    z.object({ type: z.literal("content_block_delta"), delta: z.object({ type: z.string(), text: z.string().optional() }).loose() }),
  ]),
});
const ClaudeResult = z.object({
  type: z.literal("result"),
  subtype: z.string(),
  session_id: z.string().optional(),
  is_error: z.boolean().optional(),
  result: z.string().optional(),
  errors: z.array(z.string()).optional(),
  total_cost_usd: z.number().optional(),
  usage: z.object({ input_tokens: z.number().optional(), output_tokens: z.number().optional() }).loose().optional(),
  permission_denials: z.array(z.object({ tool_name: z.string().optional() }).loose()).optional(),
});

function resultText(content: z.infer<typeof ToolResultBlock>["content"]): string {
  if (typeof content === "string") return content;
  return (content ?? []).map((p) => p.text ?? "").join("\n");
}

export function claudeAdapter(sink: Sink, sessionId: string | null = null): Adapter {
  const s = new RunState("claude", sink, sessionId);
  const tools = new Map<string, string>();
  /** A message may arrive in several lines. */
  const shown = new Set<string>();

  const handle = (raw: unknown): void => {
    const init = ClaudeInit.safeParse(raw);
    if (init.success) {
      // Each turn starts here (a steered run has several): its reply is still to come.
      s.replied = false;
      s.sessionId = init.data.session_id;
      const server = init.data.mcp_servers.find((m) => m.name === "denkocut");
      if (server && server.status === "failed") {
        s.error("DenkoCut's tools didn't start for Claude Code, so it can't see or change the video. Restart DenkoCut and try again.");
      }
      sink.working("Thinking");
      return;
    }
    if (ClaudeRetry.safeParse(raw).success) {
      sink.working("Waiting to try again");
      return;
    }
    const stream = ClaudeStream.safeParse(raw);
    if (stream.success) {
      if (stream.data.parent_tool_use_id) return;
      const event = stream.data.event;
      if (event.type === "content_block_start") {
        if (event.content_block.type === "text") s.live = "";
        const tool = event.content_block.type === "tool_use" && event.content_block.name ? denkocutTool(event.content_block.name) : null;
        if (tool) sink.working(workingLabel(tool));
      } else if (event.delta.type === "text_delta" && event.delta.text) {
        s.setLive(s.live + event.delta.text);
      }
      return;
    }
    const assistant = ClaudeAssistant.safeParse(raw);
    if (assistant.success) {
      if (assistant.data.parent_tool_use_id) return;
      const messageId = assistant.data.message.id ?? "";
      for (const block of assistant.data.message.content) {
        const text = TextBlock.safeParse(block);
        if (text.success) {
          const key = `${messageId}\n${text.data.text}`;
          if (!shown.has(key)) {
            shown.add(key);
            s.reply(text.data.text);
          }
          continue;
        }
        const use = ToolUseBlock.safeParse(block);
        if (use.success && !tools.has(use.data.id)) {
          tools.set(use.data.id, use.data.name);
          const tool = denkocutTool(use.data.name);
          if (tool) sink.working(workingLabel(tool));
        }
      }
      return;
    }
    const user = ClaudeUser.safeParse(raw);
    if (user.success) {
      if (user.data.parent_tool_use_id || typeof user.data.message.content === "string") return;
      for (const block of user.data.message.content) {
        const result = ToolResultBlock.safeParse(block);
        if (!result.success) continue;
        const name = tools.get(result.data.tool_use_id);
        const tool = name ? (denkocutTool(name) ?? name) : "a tool";
        s.step(tool, result.data.is_error === true, resultText(result.data.content));
      }
      sink.working("Thinking");
      return;
    }
    const result = ClaudeResult.safeParse(raw);
    if (result.success) {
      const r = result.data;
      if (r.session_id) s.sessionId = r.session_id;
      if (r.total_cost_usd !== undefined) s.costUsd = (s.costUsd ?? 0) + r.total_cost_usd;
      if (r.usage) s.tokens = (s.tokens ?? 0) + (r.usage.input_tokens ?? 0) + (r.usage.output_tokens ?? 0);
      const denied = [...new Set((r.permission_denials ?? []).map((d) => d.tool_name).filter((n): n is string => Boolean(n)))];
      if (denied.length > 0) s.note(`Claude Code asked to use ${denied.join(", ")}, which Chat here doesn't allow. It only has DenkoCut's tools.`);
      if (r.subtype === "success" && !r.is_error) {
        if (!s.replied && r.result) s.reply(r.result);
        return;
      }
      if (r.subtype === "error_max_turns") s.error("Stopped after too many steps. Ask again to continue.");
      else if (r.subtype === "error_max_budget_usd") s.error("Stopped at its spending limit.");
      else s.error(exitMessage("claude", null, "", r.errors?.join(" ") || r.result || null));
      return;
    }
    // Anything else (hooks, compaction, rate-limit notices) isn't shown.
  };

  return {
    handle,
    blocked: (message) => s.error(message),
    finish: (exit) => s.finish(exit),
    get sessionId() {
      return s.sessionId;
    },
  };
}

const McpCall = z.object({
  id: z.string(),
  type: z.literal("mcp_tool_call"),
  server: z.string(),
  tool: z.string(),
  status: z.string(),
  result: z.object({ content: z.array(TextPart).default([]), structured_content: z.unknown().optional() }).loose().nullish(),
  error: z.object({ message: z.string() }).nullish(),
});
const CodexMessage = z.object({ id: z.string(), type: z.literal("agent_message"), text: z.string() });
const CodexError = z.object({ id: z.string(), type: z.literal("error"), message: z.string() });
const CodexItemEvent = z.object({ type: z.enum(["item.started", "item.updated", "item.completed"]), item: z.object({ type: z.string() }).loose() });
const CodexThread = z.object({ type: z.literal("thread.started"), thread_id: z.string() });
const CodexTurnDone = z.object({
  type: z.literal("turn.completed"),
  usage: z.object({ input_tokens: z.number(), output_tokens: z.number() }).loose(),
});
const CodexTurnFailed = z.object({ type: z.literal("turn.failed"), error: z.object({ message: z.string() }) });
const CodexStreamError = z.object({ type: z.literal("error"), message: z.string() });

export function codexAdapter(sink: Sink, sessionId: string | null = null): Adapter {
  const s = new RunState("codex", sink, sessionId);

  const item = (phase: z.infer<typeof CodexItemEvent>["type"], raw: unknown): void => {
    const call = McpCall.safeParse(raw);
    if (call.success) {
      const c = call.data;
      if (phase !== "item.completed") {
        sink.working(workingLabel(c.tool));
        return;
      }
      const text = c.result?.content.map((p) => p.text ?? "").join("\n") ?? "";
      const failed = c.status === "failed" || Boolean(c.error);
      s.step(c.tool, failed, failed ? (c.error?.message ?? text) : text);
      sink.working("Thinking");
      return;
    }
    const message = CodexMessage.safeParse(raw);
    if (message.success) {
      if (phase === "item.completed") s.reply(message.data.text);
      else s.setLive(message.data.text);
      return;
    }
    const notice = CodexError.safeParse(raw);
    if (notice.success && phase === "item.completed") {
      s.note(`Codex: ${notice.data.message}`);
      return;
    }
    sink.working("Thinking");
  };

  const handle = (raw: unknown): void => {
    const thread = CodexThread.safeParse(raw);
    if (thread.success) {
      s.sessionId = thread.data.thread_id;
      return;
    }
    const event = CodexItemEvent.safeParse(raw);
    if (event.success) {
      item(event.data.type, event.data.item);
      return;
    }
    const done = CodexTurnDone.safeParse(raw);
    if (done.success) {
      s.tokens = (s.tokens ?? 0) + done.data.usage.input_tokens + done.data.usage.output_tokens;
      return;
    }
    const failed = CodexTurnFailed.safeParse(raw);
    if (failed.success) {
      s.error(exitMessage("codex", null, "", failed.data.error.message));
      return;
    }
    const error = CodexStreamError.safeParse(raw);
    if (error.success) {
      // Often a retry notice; it becomes the error only if the run then fails.
      s.lastError = error.data.message;
      return;
    }
    if (z.object({ type: z.literal("turn.started") }).safeParse(raw).success) sink.working("Thinking");
  };

  return {
    handle,
    blocked: (message) => s.error(message),
    finish: (exit) => s.finish(exit),
    get sessionId() {
      return s.sessionId;
    },
  };
}

interface RunRequest {
  runtime: CliRuntime;
  project: string;
  agent_slug: string;
  prompt: string;
  session_id: string | null;
  model: string | null;
  /** Claude Code is kept running per conversation (the desktop side's Session). */
  conversation: string | null;
  mode: AgentMode;
  area: Area;
}

type Starter = (request: RunRequest, onMessage: (message: unknown) => void) => Promise<number>;

const desktopStart: Starter = (request, onMessage) => {
  const channel = new Channel<unknown>(onMessage);
  return invoke<number>("cli_agent_run", { request, onEvent: channel });
};

async function starter(): Promise<{ start: Starter; stop: (id: number) => Promise<void> }> {
  if (inTauri) return { start: desktopStart, stop: (id) => invoke("cli_agent_stop", { runId: id }) };
  if (import.meta.env.DEV) {
    const mock = await import("../dev/mock-cli");
    return { start: mock.mockCliRun, stop: async (id) => mock.mockCliStop(id) };
  }
  throw new Error("Chat here needs the desktop app.");
}

const sessionKey = (a: Pick<CliAgent, "project" | "slug" | "conversation">) => `${a.project}\n${a.slug}\n${a.conversation ?? ""}`;
const runKey = (a: Pick<CliAgent, "project" | "slug">) => `${a.project}\n${a.slug}`;

/** A saved conversation brings its own back (setCliSession). */
const sessions = new Map<string, string>();
/** Runs going now, by agent: their id once started, and whether Stop came first. */
const running = new Map<string, { id: number | null; stopRequested: boolean; stop: (id: number) => Promise<void> }>();

export function cliSession(agent: Pick<CliAgent, "project" | "slug" | "conversation">): string | null {
  return sessions.get(sessionKey(agent)) ?? null;
}

export function setCliSession(agent: Pick<CliAgent, "project" | "slug" | "conversation">, sessionId: string): void {
  sessions.set(sessionKey(agent), sessionId);
}

export function forgetCliSession(agent: Pick<CliAgent, "project" | "slug" | "conversation">): void {
  sessions.delete(sessionKey(agent));
}

export function isCliRunning(agent: Pick<CliAgent, "project" | "slug">): boolean {
  return running.has(runKey(agent));
}

/** Resolves when the CLI exits; never throws: a failure to start is an error entry. */
export async function runCliAgent(agent: CliAgent, prompt: string, onItem: (entry: ConvEntry) => void, hooks: CliRunHooks = {}): Promise<CliRunResult> {
  const runtime = cliRuntimeOf(agent.runtime);
  const key = runKey(agent);
  const sessionId = cliSession(agent);
  const sink: Sink = { entry: onItem, text: (t) => hooks.onText?.(t), working: (l) => hooks.onWorking?.(l) };
  onItem({ kind: "user", text: prompt, at: Date.now() });
  if (running.has(key)) {
    onItem({ kind: "error", text: `${NAMES[runtime]} is still working on the last message. Wait for it, or stop it first.`, at: Date.now() });
    return { outcome: "failed", sessionId, costUsd: null, tokens: null };
  }
  const adapter = runtime === "claude" ? claudeAdapter(sink, sessionId) : codexAdapter(sink, sessionId);
  let backend: Awaited<ReturnType<typeof starter>>;
  try {
    backend = await starter();
  } catch (error) {
    onItem({ kind: "error", text: error instanceof Error ? error.message : String(error), at: Date.now() });
    return { outcome: "failed", sessionId, costUsd: null, tokens: null };
  }
  const entry = { id: null as number | null, stopRequested: false, stop: backend.stop };
  running.set(key, entry);
  sink.working("Starting");

  const result = await new Promise<CliRunResult>((resolve) => {
    let ended = false;
    const end = (r: CliRunResult) => {
      if (ended) return;
      ended = true;
      resolve(r);
    };
    const onMessage = (raw: unknown) => {
      if (ended) return;
      const message = RunMessageSchema.safeParse(raw);
      if (!message.success) return;
      const m = message.data;
      if (m.type === "event") adapter.handle(m.event);
      else if (m.type === "blocked") adapter.blocked(m.message);
      else end(adapter.finish(m));
    };
    backend
      .start(
        {
          runtime,
          project: agent.project,
          agent_slug: agent.slug,
          prompt: hooks.note ? `${hooks.note}\n\n${prompt}` : prompt,
          session_id: sessionId,
          model: agent.model ?? null,
          conversation: agent.conversation ?? null,
          mode: hooks.mode ?? "review",
          area: agent.area ?? "everything",
        },
        onMessage,
      )
      .then((id) => {
        entry.id = id;
        if (entry.stopRequested) void backend.stop(id).catch(() => undefined);
      })
      .catch((error: unknown) => {
        sink.working(null);
        onItem({ kind: "error", text: error instanceof Error ? error.message : String(error), at: Date.now() });
        end({ outcome: "failed", sessionId, costUsd: null, tokens: null });
      });
  });
  running.delete(key);
  if (result.sessionId) sessions.set(sessionKey(agent), result.sessionId);
  return result;
}

/**
 * A kept Claude Code session answers it next, in the same run. False when
 * there's nothing to steer (no run, Codex, or it just finished); then send it
 * as a new message.
 */
export async function steerCliAgent(agent: Pick<CliAgent, "project" | "slug">, text: string): Promise<boolean> {
  const run = running.get(runKey(agent));
  if (!run || run.id === null || run.stopRequested || !inTauri) return false;
  return z.boolean().parse(await invoke("cli_agent_steer", { runId: run.id, prompt: text }));
}

/** Every run, without an agent. Its "Stopped" entry follows when the CLI has exited. */
export function stopCliAgent(agent?: Pick<CliAgent, "project" | "slug">): void {
  const targets = agent ? [running.get(runKey(agent))] : [...running.values()];
  for (const run of targets) {
    if (!run) continue;
    run.stopRequested = true;
    if (run.id !== null) void run.stop(run.id).catch(() => undefined);
  }
}

/** Signed in only when that can be told without spending anything. */
export async function detectCliAgent(runtime: CliRuntime | Agent["runtime"]): Promise<CliDetection> {
  const which = cliRuntimeOf(runtime);
  if (inTauri) return CliDetectionSchema.parse(await invoke("cli_agent_detect", { runtime: which }));
  if (import.meta.env.DEV) {
    const mock = await import("../dev/mock-cli");
    return CliDetectionSchema.parse(await mock.mockCliDetect(which));
  }
  return { found: false, version: null, signed_in: null, ready: false, path: null, message: "Chat here needs the desktop app." };
}
