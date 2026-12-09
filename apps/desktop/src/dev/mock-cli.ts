// SPDX-License-Identifier: AGPL-3.0-only
// Browser preview only (see lib/bridge.ts): stands in for the Chat here runner
// (src-tauri/src/agents_cli.rs), in each CLI's recorded format
// (agent/cli-fixtures/).
//
// URL switches: `?cli=missing` (neither CLI is installed), `?cli=signed-out`,
// `?cli=blocked` (the run tries a tool that isn't DenkoCut's, and is
// stopped), `?cli=fail` (the CLI exits with an error).

import claudeLines from "../agent/cli-fixtures/claude.jsonl?raw";
import codexLines from "../agent/cli-fixtures/codex.jsonl?raw";
import proposalsData from "./fixtures/proposals.json";

type Runtime = "claude" | "codex";

interface Request {
  runtime: Runtime;
  project: string;
  agent_slug: string;
  prompt: string;
  session_id: string | null;
  model: string | null;
}

const NAMES: Record<Runtime, string> = { claude: "Claude Code", codex: "Codex" };

function mode(): string | null {
  return new URLSearchParams(window.location.search).get("cli");
}

export async function mockCliDetect(runtime: Runtime): Promise<unknown> {
  await new Promise((r) => window.setTimeout(r, 400));
  const name = NAMES[runtime];
  if (mode() === "missing") {
    const how = runtime === "claude" ? "Install it from code.claude.com, then try again." : "Install it with npm install -g @openai/codex, then try again.";
    return { found: false, version: null, signed_in: null, ready: false, path: null, message: `${name} isn't on this computer. ${how}` };
  }
  const version = runtime === "claude" ? "2.1.332 (Claude Code)" : "codex-cli 0.155.1";
  const path = runtime === "claude" ? "C:\\Users\\you\\.local\\bin\\claude.exe" : "C:\\Users\\you\\AppData\\Roaming\\npm\\codex.cmd";
  if (mode() === "signed-out") {
    const login = runtime === "claude" ? "Run claude in a terminal and sign in" : "Run codex login in a terminal";
    return { found: true, version, signed_in: false, ready: false, path, message: `Found ${name} on this computer, but it isn't signed in. ${login}, then try again.` };
  }
  return { found: true, version, signed_in: true, ready: true, path, message: `Found ${name} on this computer, signed in.` };
}

const timers = new Map<number, number[]>();
const finishers = new Map<number, () => void>();
let nextId = 1;

const SESSIONS: Record<Runtime, string> = {
  claude: "3b2f6c1e-9d4a-4f8e-b1c7-2a5d8e9f0a11",
  codex: "0199a213-81c0-7800-8aa1-bbab2a035a53",
};

function mapStrings(value: unknown, change: (s: string) => string): unknown {
  if (typeof value === "string") return change(value);
  if (Array.isArray(value)) return value.map((v) => mapStrings(v, change));
  if (value && typeof value === "object") return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, mapStrings(v, change)]));
  return value;
}

function script(request: Request): unknown[] {
  const waiting = proposalsData.proposals.find((p) => p.status === "proposed")?.id ?? proposalsData.proposals[0]?.id ?? "p1";
  const asked = request.prompt.replace(/\s+/g, " ").trim().slice(0, 80);
  const answer = `I looked at the transcript for “${asked}” and proposed one change. It's waiting for you in Changes.`;
  const half = answer.indexOf(" and ");
  const proposed = JSON.stringify({ proposal: { id: waiting, status: "proposed" }, planned_duration: 41.2 }, null, 1);
  const change = (s: string): string => {
    if (s.includes('"proposal"') || s.includes('"proposals"')) return proposed;
    if (s === "I proposed cutting one filler word." || s === "I proposed removing two long pauses.") return answer;
    if (s === "I proposed cutting ") return answer.slice(0, half);
    if (s === "one filler word.") return answer.slice(half);
    if (s === String.raw`C:\Footage\founder-update`) return request.project;
    if (request.session_id && s === SESSIONS[request.runtime]) return request.session_id;
    return s;
  };
  return (request.runtime === "claude" ? claudeLines : codexLines)
    .split(/\r?\n/)
    .filter(Boolean)
    .map((l) => mapStrings(JSON.parse(l), change));
}

export async function mockCliRun(request: Request, onMessage: (message: unknown) => void): Promise<number> {
  const id = nextId++;
  const send = (m: unknown) => onMessage(m);
  const events = script(request);
  const own: number[] = [];
  timers.set(id, own);
  let at = 300;
  const later = (ms: number, f: () => void) => {
    at += ms;
    own.push(window.setTimeout(f, at));
  };
  const exit = (extra: Record<string, unknown>) => {
    timers.delete(id);
    finishers.delete(id);
    send({ type: "exit", code: 0, stopped: false, blocked: false, stderr: "", ...extra });
  };
  finishers.set(id, () => {
    for (const t of own) window.clearTimeout(t);
    exit({ code: 1, stopped: true });
  });

  if (mode() === "blocked") {
    later(0, () => send({ type: "event", event: events[0] }));
    later(500, () => send({ type: "blocked", message: `${NAMES[request.runtime]} tried to run a command, which Chat here doesn't allow, so it was stopped.` }));
    later(100, () => exit({ code: 1, blocked: true }));
    return id;
  }
  if (mode() === "fail") {
    later(600, () => exit({ code: 1, stderr: "Error: Not logged in. Please run /login" }));
    return id;
  }
  for (const event of events) {
    const type = (event as { type?: string }).type ?? "";
    // Tool calls take a moment; streamed text is quick.
    const pause = type === "stream_event" ? 120 : type === "user" || type === "item.completed" ? 700 : 250;
    later(pause, () => send({ type: "event", event }));
  }
  later(200, () => exit({}));
  return id;
}

export function mockCliStop(id: number): void {
  finishers.get(id)?.();
}
