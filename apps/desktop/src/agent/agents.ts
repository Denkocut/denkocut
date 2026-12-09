// SPDX-License-Identifier: AGPL-3.0-only
// Agents are stored by the engine's `agent` command in .denkocut/agents.json (never keys).

import { z } from "zod";
import { CLAUDE_MODELS, hostOf, type AiSettings, type ProviderId } from "../ai/providers";
import type { BrandName } from "../ui/Brand";
import { run } from "../engine";

export const RUNTIMES = ["claude-chat", "claude-terminal", "codex-chat", "codex-terminal", "anthropic", "openrouter", "local", "compatible", "denkocut"] as const;
export type Runtime = (typeof RUNTIMES)[number];

export const AREAS = ["everything", "cuts", "captions", "broll", "audio", "color"] as const;
export type Area = (typeof AREAS)[number];

const AgentSchema = z.object({
  name: z.string(),
  slug: z.string(),
  author: z.string(),
  runtime: z.enum(RUNTIMES),
  area: z.enum(AREAS),
  model: z.string().nullish().transform((v) => v ?? null),
  paused: z.boolean().default(false),
  last_seen: z.string().nullish().transform((v) => v ?? null),
  connected: z.boolean().default(false),
});
export type Agent = z.infer<typeof AgentSchema>;

const EventSchema = z.object({
  revision: z.number(),
  time: z.string(),
  author: z.string(),
  kind: z.string(),
  proposal: z.string().nullish().transform((v) => v ?? null),
  summary: z.string(),
  area: z.string().nullish().transform((v) => v ?? null),
});
export type ActivityEvent = z.infer<typeof EventSchema>;

/**
 * Ollama's or LM Studio's mark only at their usual port. Null where there's
 * no one brand: the generic agent mark then.
 */
export function brandOf(runtime: Runtime, baseURL?: string): BrandName | null {
  if (runtime === "claude-chat" || runtime === "claude-terminal") return "claude";
  if (runtime === "codex-chat" || runtime === "codex-terminal") return "openai";
  if (runtime === "anthropic" || runtime === "denkocut") return "claude";
  if (runtime === "openrouter") return "openrouter";
  if (runtime === "local" && baseURL) {
    const port = (() => {
      try {
        return new URL(baseURL).port;
      } catch {
        return "";
      }
    })();
    if (port === "11434") return "ollama";
    if (port === "1234") return "lmstudio";
  }
  return null;
}

/** Null for Claude Code and Codex, which bring their own. */
export function providerOf(runtime: Runtime): ProviderId | null {
  switch (runtime) {
    case "anthropic":
      return "anthropic";
    case "openrouter":
      return "openrouter";
    case "local":
      return "local";
    case "compatible":
      return "custom";
    case "denkocut":
      return "denkocut";
    default:
      return null;
  }
}

export function runtimeFor(provider: ProviderId): Runtime {
  return provider === "custom" ? "compatible" : provider;
}

export const isTerminal = (runtime: Runtime): boolean => runtime === "claude-terminal" || runtime === "codex-terminal";
export const isCliChat = (runtime: Runtime): boolean => runtime === "claude-chat" || runtime === "codex-chat";
export function toolName(runtime: Runtime): "Claude Code" | "Codex" | null {
  if (runtime.startsWith("claude-")) return "Claude Code";
  if (runtime.startsWith("codex-")) return "Codex";
  return null;
}

export const AREA_LABEL: Record<Area, string> = {
  everything: "Everything",
  cuts: "Cuts and takes",
  captions: "Captions",
  broll: "B-roll",
  audio: "Audio",
  color: "Color",
};

export const AREA_HINT: Record<Area, string> = {
  everything: "It can change anything in the edit.",
  cuts: "It changes cuts, restores, takes and the order of clips, and nothing else.",
  captions: "It changes caption settings and caption text, and nothing else.",
  broll: "It changes B-roll, stills and graphics over the main video, and nothing else.",
  audio: "It changes levels, music and J and L cuts, and nothing else.",
  color: "It changes grades, looks and colour matches, and nothing else.",
};

/** Short enough for a narrow column. */
export const STARTERS: Record<Area, readonly string[]> = {
  everything: ["Make a first cut from my clips", "Cut the pauses and filler words", "Add captions", "Get it under 60 seconds"],
  cuts: ["Make a first cut from my clips", "Cut the pauses and filler words", "Remove repeated takes", "Get it under 60 seconds"],
  captions: ["Add captions", "Highlight each word as it’s spoken", "Fix typos in the captions"],
  broll: ["Find moments that need B-roll", "Add B-roll from my clips", "Add a title at the start"],
  audio: ["Smooth the sound at every cut", "Even out the volume", "Put music under my voice"],
  color: ["Make every take match", "Give it a warm look", "Fix shots that are too dark"],
};

export function areaInSentence(area: Area): string {
  return area === "broll" ? "B-roll" : AREA_LABEL[area].toLowerCase();
}

const WORD_CHAR = /[\p{L}\p{N}_-]/u;

/**
 * Exactly as the engine makes it (agents.rs `slug`): "Claude, B-roll" is
 * claude-b-roll, and its changes are recorded as agent:claude-b-roll.
 */
export function slugOf(name: string): string {
  let out = "";
  for (const c of name.trim().toLowerCase()) {
    if (WORD_CHAR.test(c)) out += c;
    else if (!out.endsWith("-")) out += "-";
  }
  return out.replace(/^-+|-+$/g, "");
}

export const NAME_MAX = 40;

export type NameCheck = { ok: true; name: string; slug: string } | { ok: false; problem: string };

/** By the engine's rules; `except` is the renamed agent's own slug. */
export function checkName(typed: string, agents: readonly Agent[], except?: string): NameCheck {
  const name = typed.replace(/\s+/g, " ").trim();
  if (!name) return { ok: false, problem: "Add a name to continue." };
  if (Array.from(name).length > NAME_MAX) return { ok: false, problem: `Use ${NAME_MAX} characters or fewer.` };
  const odd = Array.from(name).find((c) => !/[\p{L}\p{N} _,.-]/u.test(c));
  if (odd) return { ok: false, problem: `Use letters, numbers, spaces and - _ , . only, not “${odd}”.` };
  if (!/[\p{L}\p{N}]/u.test(name)) return { ok: false, problem: "Use at least one letter or number." };
  const slug = slugOf(name);
  const taken = agents.find((a) => a.slug !== except && (a.slug === slug || a.name.toLowerCase() === name.toLowerCase()));
  if (taken) return { ok: false, problem: `There’s already an agent called ${taken.name}. Choose another name.` };
  return { ok: true, name, slug };
}

const ROLE: Record<Area, [name: string, inSentence: string]> = {
  everything: ["Editor", "editor"],
  cuts: ["Story editor", "story editor"],
  captions: ["Captioner", "captioner"],
  broll: ["B-roll editor", "B-roll editor"],
  audio: ["Sound editor", "sound editor"],
  color: ["Colorist", "colorist"],
};

export function suggestedName(kind: string, area: Area, agents: readonly Agent[] = []): string {
  const [role, inSentence] = ROLE[area];
  const withTool = `${kind} ${inSentence}`;
  for (const name of [role, withTool]) {
    if (checkName(name, agents).ok) return name;
  }
  for (let n = 2; ; n++) {
    const name = `${withTool} ${n}`;
    if (checkName(name, agents).ok) return name;
  }
}

/**
 * Both tools take `mcp add <name> -- <command>`. The server is named after
 * the agent so two terminal agents don't overwrite each other.
 */
export function terminalCommand(runtime: Runtime, slug: string): string {
  const cli = runtime.startsWith("codex-") ? "codex" : "claude";
  return `${cli} mcp add denkocut-${slug} -- denkocut mcp --as agent:${slug}`;
}

export function cliFlag(slug: string): string {
  return `--as agent:${slug}`;
}

export function modelName(agent: Pick<Agent, "runtime" | "model">, settings: AiSettings): string {
  const provider = providerOf(agent.runtime);
  if (!provider || !agent.model) return "No model chosen";
  const saved = settings.providers[provider].model;
  if (saved && saved.id === agent.model) return saved.name;
  return CLAUDE_MODELS.find((m) => m.id === agent.model)?.name ?? agent.model;
}

export function runtimeLabel(agent: Pick<Agent, "runtime" | "model">, settings: AiSettings): string {
  switch (agent.runtime) {
    case "claude-chat":
      return "Claude Code, runs here";
    case "codex-chat":
      return "Codex, runs here";
    case "claude-terminal":
      return "Claude Code, in your terminal";
    case "codex-terminal":
      return "Codex, in your terminal";
    case "anthropic":
      return `${modelName(agent, settings)}, your key`;
    case "openrouter":
      return `${modelName(agent, settings)}, OpenRouter`;
    case "local":
      return `${modelName(agent, settings)}, on this computer`;
    case "compatible":
      return `${modelName(agent, settings)}, ${hostOf(settings.providers.custom.baseURL) || "compatible service"}`;
    case "denkocut":
      return `${modelName(agent, settings)}, DenkoCut AI`;
  }
}

export type AgentStatus = "working" | "paused" | "connected" | "waiting" | "ready";

export function statusOf(agent: Agent, working: boolean): AgentStatus {
  if (agent.paused) return "paused";
  if (working) return "working";
  if (isTerminal(agent.runtime)) return agent.connected ? "connected" : "waiting";
  return "ready";
}

export const STATUS_LABEL: Record<AgentStatus, string> = {
  working: "Working",
  paused: "Paused",
  connected: "Connected",
  waiting: "Not connected yet",
  ready: "Ready",
};

/** A poll can return events already shown; the newest copy of one wins. */
export function mergeEvents(known: readonly ActivityEvent[], incoming: readonly ActivityEvent[]): ActivityEvent[] {
  if (incoming.length === 0) return known as ActivityEvent[];
  const byRevision = new Map<number, ActivityEvent>();
  for (const e of known) byRevision.set(e.revision, e);
  for (const e of incoming) byRevision.set(e.revision, e);
  return [...byRevision.values()].sort((a, b) => a.revision - b.revision);
}

/** Each on its own, so one the app doesn't know (a newer runtime) doesn't hide the rest. */
function parseAgents(raw: unknown): Agent[] {
  const list = z.object({ agents: z.array(z.unknown()) }).parse(raw).agents;
  return list.flatMap((a) => {
    const parsed = AgentSchema.safeParse(a);
    return parsed.success ? [parsed.data] : [];
  });
}

export async function listAgents(project: string): Promise<Agent[]> {
  return parseAgents(await run("agent", { project, action: "list" }));
}

export interface NewAgent {
  name: string;
  runtime: Runtime;
  area: Area;
  model: string | null;
}

export async function addAgent(project: string, agent: NewAgent): Promise<Agent[]> {
  return parseAgents(await run("agent", { project, action: "add", name: agent.name, runtime: agent.runtime, area: agent.area, model: agent.model ?? undefined }));
}

export async function changeAgent(
  project: string,
  name: string,
  change: { action: "remove" | "pause" | "resume" } | { action: "set"; runtime?: Runtime; area?: Area; model?: string | null; new_name?: string },
): Promise<Agent[]> {
  const { action, ...rest } = change;
  const args: Record<string, unknown> = { project, action, name };
  for (const [k, v] of Object.entries<unknown>(rest)) if (v !== undefined && v !== null) args[k] = v;
  return parseAgents(await run("agent", args));
}

const ActivitySchema = z.object({ revision: z.number(), more: z.boolean().default(false), events: z.array(z.unknown()) });

/** The engine pages at 500 events; this reads every page. */
export async function readActivity(project: string, since: number): Promise<{ revision: number; events: ActivityEvent[] }> {
  let revision = since;
  const events: ActivityEvent[] = [];
  for (let page = 0; page < 50; page++) {
    const raw = ActivitySchema.parse(await run("activity", { project, since: revision }));
    revision = raw.revision;
    for (const e of raw.events) {
      const parsed = EventSchema.safeParse(e);
      if (parsed.success) events.push(parsed.data);
    }
    if (!raw.more) break;
  }
  return { revision, events };
}

/** Nothing comes after a revision this far ahead, so no events are read. */
export async function latestRevision(project: string): Promise<number> {
  return ActivitySchema.parse(await run("activity", { project, since: 2 ** 52 })).revision;
}

const NOTE_LINES = 12;

/**
 * Put before an agent's next message, so agents working on one video stay in
 * step without having to ask. Its own changes are left out.
 */
export function whatOthersChanged(events: readonly ActivityEvent[], self: string): string | null {
  const others = events.filter((e) => e.author !== self);
  if (others.length === 0) return null;
  const who = (author: string) => (author === "human" ? "The person" : author);
  const lines = others.slice(-NOTE_LINES).map((e) => `- ${who(e.author)} ${e.kind}${e.proposal ? ` ${e.proposal}` : ""}: ${e.summary}`);
  const earlier = others.length - lines.length;
  return [
    "Since your last message, others changed this video:",
    ...(earlier > 0 ? [`- …and ${earlier} earlier changes (read \`activity\` for them)`] : []),
    ...lines,
    "Work from the edit as it is now.",
  ].join("\n");
}

export async function readNotes(project: string): Promise<string> {
  return z.object({ body: z.string() }).parse(await run("notes", { project })).body;
}

/** `seen` is undefined before its first message in this session. */
export function notesNote(body: string, seen: string | undefined): string | null {
  if (body === (seen ?? "")) return null;
  if (!body) return "The video's notes were cleared.";
  return `${seen === undefined ? "The video's notes" : "The video's notes changed"} (its brief and the person's standing instructions; every agent on the video follows them):\n<notes>\n${body}\n</notes>`;
}

/**
 * So the agent waits for them or works around them instead of taking them
 * for clips without words.
 */
export function transcribingNote(coming: readonly string[]): string | null {
  if (coming.length === 0) return null;
  return `Still being transcribed in the background, next first: ${coming.join(", ")}. Their words aren't in \`transcript\` yet (a clip with no speech gets none). Work on the clips that are ready; for one you need now, \`transcribe --media <id>\` waits for its transcript.`;
}

/** For when the engine has no `agent` command. */
export function sessionAgent(agent: NewAgent): Agent {
  const slug = slugOf(agent.name);
  return { ...agent, slug, author: `agent:${slug}`, paused: false, last_seen: null, connected: false };
}
