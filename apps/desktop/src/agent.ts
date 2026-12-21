// It edits through the engine's own commands, the same ones (names,
// descriptions, inputs) the MCP server gives Claude Code and Codex, with the
// agent guide as its instructions.

import Anthropic from "@anthropic-ai/sdk";
import { z } from "zod";
import { makeClient } from "./ai/client";
import { costOf, hostOf, serviceName, type Connection } from "./ai/providers";
import { run, ProposalSchema, RenderSchema, type Author, type RenderResult } from "./engine";
import { madeIn, stepLabel, workingLabel } from "./agent/cli";
import { call, refusalMessage } from "./lib/bridge";
import { isSmallFix } from "./lib/edit";
import type { AgentMode } from "./lib/prefs";
import type { Area } from "./agent/agents";

export type ChatEntry =
  | { kind: "user"; text: string; at: number }
  | { kind: "assistant"; text: string; at: number }
  | { kind: "step"; text: string; failed: boolean; at: number; detail?: string }
  | { kind: "error"; text: string; at: number }
  | { kind: "stopped"; text: string; at: number };

const DEFAULT_AUTHOR = "agent:claude" as const;
const PICTURE_TOOLS = new Set(["shots", "graphic-preview"]);
const Picture = z.object({ path: z.string() });
const PicturesSchema = z.object({
  stills_allowed: z.boolean(),
  stills: z.array(Picture).default([]),
  sheet: Picture.nullish(),
  strip: Picture.nullish(),
});

export interface AgentPicture {
  path: string;
  media_type: "image/jpeg" | "image/png";
}

export function picturesIn(text: string): AgentPicture[] {
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch {
    return [];
  }
  const parsed = PicturesSchema.safeParse(json);
  if (!parsed.success || !parsed.data.stills_allowed) return [];
  const { stills, sheet, strip } = parsed.data;
  return [...stills, sheet, strip].flatMap((p) => (p ? [{ path: p.path, media_type: p.path.toLowerCase().endsWith(".png") ? ("image/png" as const) : ("image/jpeg" as const) }] : []));
}

const MAX_STEPS = 30;
const MAX_RESULT_CHARS = 20000;

const INTRO = `You are the editing agent inside DenkoCut, a video editor people direct in plain language.

You edit through tools that are the engine's commands, exactly like its MCP tools (see the guide below, and its notes on MCP). The project is filled in for you: leave out \`project\`. The person chose what lands straight away: every change, only pause and filler-word cuts, or nothing until they review it. Each tool result gives a change's status: "applied" is on the timeline now, "proposed" waits for their review in the Changes panel. The person can undo any change in Changes, so act rather than asking for approval. \`apply\` applies waiting changes when the person asks you to.

A message may start with "About these words (m1.w4..m1.w9): ..." when the person selected words in the transcript: that's the part they mean. It may also start with the video's notes (its brief and the person's standing instructions, which every agent follows) what others changed since your last message, and which clips are still being transcribed: follow the notes, and work from the edit as it is now. When the person gives the brief or an instruction meant for the whole video, add it to the notes with \`notes\`.

How to work:
- Act on the brief rather than asking questions. Ask only when the intent is genuinely unclear, and ask one question at a time.
- Give every change a short, concrete reason; the person reads it in Changes.
- Prefer a few well-grouped changes over many tiny ones. Cut whole sentences or phrases at word boundaries.
- Keep what carries meaning. When the person wants a target length, compare it with the planned length and cut the least important sentences.
- When you're done, say in two or three plain sentences what you changed and the new length, and what still waits for review, if anything. Never claim a change is applied unless its status is "applied". Don't use markdown headings or tables.`;

/**
 * A model on this computer often has a context of a few thousand tokens
 * (silently cut when it's exceeded): the core commands only, and a short
 * guide instead of the full one (about 30k tokens).
 */
const LOCAL_TOOLS = new Set(["status", "transcript", "timeline", "proposals", "clean", "cut", "restore", "clip", "captions", "undo", "render"]);
const LOCAL_GUIDE = `How editing works here:
- The project is a folder of clips with ids like m1, m2. Every transcribed word has an id like m1.w12.
- status shows the clips, which are in the edit, and the edit's planned length in seconds.
- transcript shows what was said, with word-id ranges per line. Words already removed appear ~~struck through~~.
- clean cuts long pauses, filler words, repeated takes and clips without speech. Run it once.
- cut and restore take a word range (words: "m1.w10..m1.w15") or a clip with from and to seconds (media, from, to). clip includes, leaves out or trims a whole clip. captions changes caption settings. Every change needs a reason.
- render makes a preview the person can watch (target "16x9" or "9x16").`;

/**
 * Its area's tastes are loaded for it, so it has them before its first change
 * rather than only if it thinks to fetch them. The person's editing
 * preferences come last and win over all of it.
 */
export function agentInstructions(parts: {
  intro: string;
  guide: string;
  taste: string | null;
  broll: string | null;
  color: string | null;
  captions: string | null;
  sound: string | null;
  others?: readonly string[];
  preferences: string | null;
}): string {
  const taste = parts.taste
    ? `\n\n---\n\nDenkoCut's editing taste follows: the \`editing-taste\` skill, already loaded, so don't fetch it with \`skill\`. Do read the playbook it names and its \`review\` part (\`skill\` with action show, name editing-taste and part).\n\n${parts.taste}`
    : "";
  const broll = parts.broll
    ? `\n\n---\n\nDenkoCut's B-roll taste follows: the \`broll-taste\` skill, already loaded, so don't fetch it with \`skill\`. Do read the parts its steps name (\`skill\` with action show, name broll-taste and part).\n\n${parts.broll}`
    : "";
  const color = parts.color
    ? `\n\n---\n\nDenkoCut's colour taste follows: the \`color-taste\` skill, already loaded, so don't fetch it with \`skill\`. Do read the parts its steps name (\`skill\` with action show, name color-taste and part).\n\n${parts.color}`
    : "";
  const captions = parts.captions
    ? `\n\n---\n\nDenkoCut's caption taste follows: the \`caption-taste\` skill, already loaded, so don't fetch it with \`skill\`. Do read the parts its steps name (\`skill\` with action show, name caption-taste and part).\n\n${parts.captions}`
    : "";
  const sound = parts.sound
    ? `\n\n---\n\nDenkoCut's sound taste follows: the \`sound-taste\` skill, already loaded, so don't fetch it with \`skill\`. Do read the parts its steps name (\`skill\` with action show, name sound-taste and part).\n\n${parts.sound}`
    : "";
  const others = parts.others?.length
    ? `\n\n---\n\nDenkoCut's other tastes (${parts.others.map((n) => `\`${n}\``).join(", ")}) are for other areas: read one with \`skill\` (action show) if a change of yours needs it.`
    : "";
  const preferences = parts.preferences ? `\n\n${parts.preferences}` : "";
  return `${parts.intro}\n\n${parts.guide}${taste}${broll}${color}${captions}${sound}${others}${preferences}`;
}

const LEFT_OUT: Record<string, string> = {
  init: "makes a project somewhere else",
  copy: "copies the project somewhere else",
  agent: "the agents on the video are the person's to change",
  conversation: "the app saves the conversation itself",
  poster: "makes the Media panel's thumbnails",
  apply: "the apply tool below takes its place and follows the person's setting",
};

/** In review mode the person makes every one. */
const DECISIONS = new Set(["undo", "redo"]);

const TASTES = ["editing-taste", "broll-taste", "color-taste", "caption-taste", "sound-taste"] as const;

const EngineToolsSchema = z.object({
  instructions: z.string(),
  tools: z.array(z.object({ name: z.string().min(1), description: z.string(), input_schema: z.record(z.string(), z.unknown()) })),
  tastes: z.array(z.string()).default([...TASTES]),
});
type EngineTools = z.infer<typeof EngineToolsSchema>;

/**
 * Without `project` (filled in for it) and `apply` (applying goes through
 * the apply tool, which follows the person's setting).
 */
export function agentInputs(engineSchema: Record<string, unknown>): { schema: Anthropic.Beta.BetaTool.InputSchema; takesProject: boolean } {
  const schema = structuredClone(engineSchema) as { properties?: Record<string, unknown>; required?: unknown };
  const takesProject = schema.properties !== undefined && "project" in schema.properties;
  if (schema.properties) {
    delete schema.properties.project;
    delete schema.properties.apply;
  }
  if (Array.isArray(schema.required)) {
    schema.required = schema.required.filter((r) => r !== "project" && r !== "apply");
  }
  return { schema: { ...schema, type: "object" } as Anthropic.Beta.BetaTool.InputSchema, takesProject };
}

const engineTools = new Map<Area, Promise<EngineTools>>();

/** Read once per area (they're built into the app); read again after a failure. */
function loadEngineTools(area: Area): Promise<EngineTools> {
  const known = engineTools.get(area);
  if (known) return known;
  const loading = call("engine_tools", { area }).then((value) => EngineToolsSchema.parse(value));
  loading.catch(() => {
    if (engineTools.get(area) === loading) engineTools.delete(area);
  });
  engineTools.set(area, loading);
  return loading;
}

const STOPPED = "Stopped. What it changed before you stopped it is in Changes.";

class ToolInputError extends Error {}

interface AgentTool {
  definition: Anthropic.Beta.BetaTool;
  execute: (input: unknown) => Promise<string>;
}

function toInputSchema(schema: z.ZodType): Anthropic.Beta.BetaTool.InputSchema {
  const json = z.toJSONSchema(schema) as Record<string, unknown>;
  delete json["$schema"];
  return { ...json, type: "object" };
}

function defineTool<S extends z.ZodType>(
  name: string,
  description: string,
  schema: S,
  handler: (input: z.infer<S>) => Promise<string>,
): AgentTool {
  return {
    definition: { name, description, input_schema: toInputSchema(schema) },
    execute: async (raw) => {
      // Tool input is model output: validate it before running anything.
      const parsed = schema.safeParse(raw);
      if (!parsed.success) {
        throw new ToolInputError(`Invalid input: ${parsed.error.message}`);
      }
      return handler(parsed.data);
    },
  };
}

function asText(value: unknown): string {
  if (value && typeof value === "object" && "text" in value && typeof value.text === "string") {
    return value.text;
  }
  const text = JSON.stringify(value, null, 1);
  return text.length > MAX_RESULT_CHARS ? `${text.slice(0, MAX_RESULT_CHARS)}\n…(truncated)` : text;
}

export interface AgentHooks {
  mode: () => AgentMode;
  onProjectChanged: () => void;
  onPreview: (render: RenderResult) => void;
  onEntry: (entry: ChatEntry) => void;
  /** `dollars` is null when the price isn't known. */
  onUsage: (dollars: number | null, tokens: number) => void;
  /** "" once it's done (it then arrives through onEntry). */
  onText?: (text: string) => void;
  onWorking?: (label: string | null) => void;
  /** agent:claude when left out. */
  author?: Author;
  role?: () => string;
  /** Everything when left out. */
  area?: () => Area;
  /** Only these engine commands, and no `apply`. */
  tools?: readonly string[];
}

/**
 * Alternating user and assistant turns, starting with the person and ending
 * with the agent, as the Messages API needs: neighbouring turns from the same
 * side are joined.
 */
export function textTurns(entries: readonly ChatEntry[]): Anthropic.Beta.BetaMessageParam[] {
  const turns: { role: "user" | "assistant"; text: string }[] = [];
  for (const e of entries) {
    if (e.kind !== "user" && e.kind !== "assistant") continue;
    const text = e.text.trim();
    if (!text) continue;
    const last = turns[turns.length - 1];
    if (last && last.role === e.kind) last.text += `

${text}`;
    else turns.push({ role: e.kind, text });
  }
  while (turns.length > 0 && turns[0]!.role !== "user") turns.shift();
  while (turns.length > 0 && turns[turns.length - 1]!.role !== "assistant") turns.pop();
  return turns.map((t) => ({ role: t.role, content: t.text }));
}

export class EditorAgent {
  private messages: Anthropic.Beta.BetaMessageParam[] = [];
  private tools: AgentTool[] = [];
  private system = "";
  private preparedFor: { size: "local" | "full"; area: Area } | null = null;
  private working = false;
  private steering: string[] = [];

  private readonly author: Author;

  constructor(
    private readonly project: string,
    private readonly hooks: AgentHooks,
  ) {
    this.author = hooks.author ?? DEFAULT_AUTHOR;
  }

  private async prepare(connection: Connection): Promise<void> {
    const size = connection.provider === "local" ? "local" : "full";
    const wanted = this.hooks.area?.() ?? "everything";
    // When the area changes mid-conversation it gets every command: the
    // calls it already made stay ones it can make, and the new area's are there.
    const area = this.preparedFor && this.messages.length > 0 && this.preparedFor.area !== wanted ? "everything" : wanted;
    if (this.preparedFor?.size === size && this.preparedFor.area === area) return;
    const engine = await loadEngineTools(area);
    const only = this.hooks.tools;
    const offered = engine.tools.filter((t) => (only ? only.includes(t.name) : !(t.name in LEFT_OUT) && (size === "full" || LOCAL_TOOLS.has(t.name))));
    const tools = offered.map((t) => this.engineTool(t));
    if (!only) {
      tools.push(
        defineTool(
          "apply",
          "Apply changes waiting for review, by id, when the person asks you to. Depending on the person's setting you may apply none, only pause and filler-word cuts, or everything; anything you may not apply keeps waiting for their review.",
          z.object({ ids: z.array(z.string()).min(1) }),
          async (i) => this.applyWithinMode(i.ids),
        ),
      );
    }
    const role = this.hooks.role ? `\n\n${this.hooks.role()}` : "";
    // Preferences follow the guide, which they win over. Read fresh: they change.
    const preferences = await call("agent_preferences")
      .then((v) => z.string().nullable().parse(v))
      .catch(() => null);
    // The taste this project would use: its own skill or the person's, else the built-in one.
    const skillBody = (name: string): Promise<string | null> =>
      size === "full" && engine.tastes.includes(name)
        ? run("skill", { project: this.project, action: "show", name }, this.author)
            .then((v) => z.object({ body: z.string() }).parse(v).body)
            .catch(() => null)
        : Promise.resolve(null);
    const [taste, broll, color, captions, sound] = await Promise.all([
      skillBody("editing-taste"),
      skillBody("broll-taste"),
      skillBody("color-taste"),
      skillBody("caption-taste"),
      skillBody("sound-taste"),
    ]);
    this.system = agentInstructions({
      intro: `${INTRO}${role}`,
      guide: size === "full" ? engine.instructions : LOCAL_GUIDE,
      taste,
      broll,
      color,
      captions,
      sound,
      others: size === "full" ? TASTES.filter((t) => !engine.tastes.includes(t)) : [],
      preferences,
    });
    this.tools = tools;
    this.preparedFor = { size, area };
  }

  private engineTool(info: EngineTools["tools"][number]): AgentTool {
    const { schema, takesProject } = agentInputs(info.input_schema);
    return {
      definition: { name: info.name, description: info.description, input_schema: schema },
      execute: async (raw) => {
        // Tool input is model output: an object is all that's checked here; the engine checks every field.
        const parsed = z.record(z.string(), z.unknown()).safeParse(raw ?? {});
        if (!parsed.success) {
          throw new ToolInputError("Invalid input: give the tool's fields as one object.");
        }
        if (DECISIONS.has(info.name) && this.hooks.mode() === "review") {
          return "Not done: the person makes every decision about changes in this app. Tell them what to undo or redo.";
        }
        const input: Record<string, unknown> = { ...parsed.data };
        delete input.apply;
        if (takesProject) input.project = this.project;
        // The engine applies what the mode covers as it records each change, in the same step.
        const mode = this.hooks.mode();
        const result = await run(info.name, input, this.author, mode === "review" ? undefined : mode);
        if (info.name === "render") {
          const render = RenderSchema.safeParse(result);
          if (render.success) this.hooks.onPreview(render.data);
        }
        return asText(result);
      },
    };
  }

  get projectPath(): string {
    return this.project;
  }

  get hasHistory(): boolean {
    return this.messages.length > 0;
  }

  /**
   * Only the words are kept (no tool calls or thinking, which belong to the
   * model that made them); does nothing once this agent has messages of its own.
   */
  seed(entries: readonly ChatEntry[]): void {
    if (this.messages.length > 0) return;
    this.messages = textTurns(entries);
  }

  /** Needed when the model changes: replies carry model-specific thinking that another model rejects. */
  reset(): void {
    this.messages = [];
  }

  // Tool inputs here are short (word ranges, ids), so tools are sent without
  // eager input streaming: the API keeps validating them, and compatible
  // services never see a field they may not know.
  private request(connection: Connection): Anthropic.Beta.Messages.MessageCreateParamsNonStreaming {
    const tools = this.tools.map((t) => t.definition);
    // DenkoCut AI passes Claude's own options on to Anthropic.
    if (connection.provider !== "anthropic" && connection.provider !== "denkocut") {
      // Compatible services get a plain request: Claude-only options can be rejected there.
      return { model: connection.model.id, max_tokens: 8192, system: this.system, tools, messages: this.messages };
    }
    // Long edit conversations: the tools and guide are cached (the system
    // breakpoint), the conversation so far too (top-level caching), and the
    // API summarises early turns once the conversation gets long (compaction;
    // its blocks come back in the reply's content, which is kept whole).
    const params: Anthropic.Beta.Messages.MessageCreateParamsNonStreaming = {
      model: connection.model.id,
      max_tokens: 64000,
      output_config: { effort: "high" },
      system: [{ type: "text", text: this.system, cache_control: { type: "ephemeral" } }],
      cache_control: { type: "ephemeral" },
      context_management: { edits: [{ type: "compact_20260112" }] },
      betas: ["compact-2026-01-12"],
      tools,
      messages: this.messages,
    };
    if (connection.model.id === "claude-opus-5-5") {
      params.betas = ["compact-2026-01-12", "server-side-fallback-2026-07-01"];
      params.fallbacks = "default";
    }
    return params;
  }

  private async applyWithinMode(ids: string[]): Promise<string> {
    const mode = this.hooks.mode();
    if (mode === "review") {
      return "Not applied: the person reviews every change in this app. Tell them which proposals to apply.";
    }
    let allowed = ids;
    let held: string[] = [];
    if (mode === "small") {
      const list = z
        .object({ proposals: z.array(ProposalSchema) })
        .parse(await run("proposals", { project: this.project, all: true }, this.author)).proposals;
      const small = new Set(list.filter(isSmallFix).map((p) => p.id));
      allowed = ids.filter((id) => small.has(id));
      held = ids.filter((id) => !small.has(id));
    }
    const parts: string[] = [];
    if (allowed.length > 0) {
      parts.push(asText(await run("apply", { project: this.project, ids: allowed }, this.author)));
    }
    if (held.length > 0) {
      parts.push(
        `Not applied, waiting for the person's review: ${held.join(", ")}. In this mode only pause and filler-word cuts are applied automatically.`,
      );
    }
    return parts.join("\n");
  }

  /** `echo: false` when the message is already shown. */
  async send(text: string, connection: Connection, echo = true, signal?: AbortSignal, note?: string): Promise<void> {
    // The note (what others changed meanwhile) goes to the model only; the chat shows the person's words.
    this.messages.push({ role: "user", content: note ? `${note}\n\n${text}` : text });
    if (echo) {
      this.hooks.onEntry({ kind: "user", text, at: Date.now() });
    }
    await this.run(connection, signal);
  }

  /**
   * Given to the model with its next request, after the results of the tools
   * it's calling. False when it isn't working; send it as a new message then.
   */
  steer(text: string): boolean {
    if (!this.working) return false;
    this.steering.push(text);
    this.hooks.onEntry({ kind: "user", text, at: Date.now() });
    return true;
  }

  private takeSteering(): Anthropic.Beta.BetaTextBlockParam[] {
    const blocks = this.steering.map((text) => ({ type: "text" as const, text }));
    this.steering = [];
    return blocks;
  }

  get canRetry(): boolean {
    return this.messages[this.messages.length - 1]?.role === "user";
  }

  private async stillsIn(text: string): Promise<Anthropic.Beta.BetaImageBlockParam[]> {
    const images: Anthropic.Beta.BetaImageBlockParam[] = [];
    for (const picture of picturesIn(text)) {
      try {
        const data = z.string().parse(await call("read_still", { project: this.project, path: picture.path }));
        images.push({ type: "image", source: { type: "base64", media_type: picture.media_type, data } });
      } catch {
        // Its path is still in the text.
      }
    }
    return images;
  }

  async retry(connection: Connection, signal?: AbortSignal): Promise<void> {
    if (this.canRetry) {
      await this.run(connection, signal);
    }
  }

  private async run(connection: Connection, signal?: AbortSignal): Promise<void> {
    const client = makeClient(connection.provider, connection.baseURL);
    const working = (label: string | null) => this.hooks.onWorking?.(label);
    // The text block streaming in now, kept so a stop mid-sentence still shows what was written.
    let live = "";

    this.working = true;
    try {
      await this.prepare(connection);
      for (let step = 0; step < MAX_STEPS; step++) {
        if (signal?.aborted) {
          this.hooks.onEntry({ kind: "stopped", text: STOPPED, at: Date.now() });
          return;
        }
        working("Thinking");
        const stream = client.beta.messages.stream(this.request(connection), { signal });
        stream.on("text", (_delta, snapshot) => {
          if (live === "") {
            working(null);
          }
          live = snapshot;
          this.hooks.onText?.(snapshot);
        });
        stream.on("contentBlock", (block) => {
          if (block.type === "text") {
            live = "";
            this.hooks.onText?.("");
            if (block.text.trim()) {
              this.hooks.onEntry({ kind: "assistant", text: block.text.trim(), at: Date.now() });
            }
          }
        });
        const response = await stream.finalMessage();
        working(null);

        const usage = response.usage;
        this.hooks.onUsage(costOf(usage, connection.model.price), (usage.input_tokens || 0) + (usage.output_tokens || 0));

        // Keep the full content (including thinking blocks) for the next turn.
        this.messages.push({ role: "assistant", content: response.content });

        if (response.stop_reason === "refusal") {
          this.hooks.onEntry({ kind: "error", text: "The model declined this request.", at: Date.now() });
          return;
        }
        if (response.stop_reason === "pause_turn") {
          continue;
        }
        if (response.stop_reason === "max_tokens") {
          this.hooks.onEntry({ kind: "error", text: "The reply was cut off because it ran too long. Try a narrower request.", at: Date.now() });
          return;
        }
        // Some compatible servers report a stop reason other than tool_use
        // even when they call tools, so look at the content itself.
        const calls = response.content.filter((block) => block.type === "tool_use");
        if (calls.length === 0) {
          // The person said more while it worked: answer that before stopping.
          const more = this.takeSteering();
          if (more.length === 0) return;
          this.messages.push({ role: "user", content: more });
          continue;
        }

        // Every call gets a result, even after Stop, so the conversation stays
        // valid for the next message. An engine command can't be interrupted,
        // so a stop takes effect once the running one ends.
        const results: Anthropic.Beta.BetaToolResultBlockParam[] = [];
        for (const block of calls) {
          if (signal?.aborted) {
            results.push({ type: "tool_result", tool_use_id: block.id, content: "Not run: the person stopped the agent.", is_error: true });
            continue;
          }
          const tool = this.tools.find((t) => t.definition.name === block.name);
          let content: string;
          let isError = false;
          working(workingLabel(block.name));
          try {
            if (!tool) {
              throw new ToolInputError(`Unknown tool ${block.name}`);
            }
            content = await tool.execute(block.input);
          } catch (error) {
            isError = true;
            content = error instanceof Error ? error.message : String(error);
          }
          working(null);
          const label = stepLabel(block.name, !isError && madeIn(block.name, content));
          this.hooks.onEntry({ kind: "step", text: label, failed: isError, at: Date.now(), ...(isError ? { detail: content } : {}) });
          const stills =
            !isError && PICTURE_TOOLS.has(block.name) && (connection.provider === "anthropic" || connection.provider === "denkocut") ? await this.stillsIn(content) : [];
          results.push({ type: "tool_result", tool_use_id: block.id, content: stills.length > 0 ? [{ type: "text", text: content }, ...stills] : content, is_error: isError });
        }
        // What the person said meanwhile rides along after the results.
        this.messages.push({ role: "user", content: [...results, ...this.takeSteering()] });
        this.hooks.onProjectChanged();
      }
      this.hooks.onEntry({ kind: "error", text: "Stopped after too many steps. Ask again to continue.", at: Date.now() });
    } catch (error) {
      working(null);
      if (live.trim()) {
        this.hooks.onEntry({ kind: "assistant", text: live.trim(), at: Date.now() });
      }
      this.hooks.onText?.("");
      if (signal?.aborted || error instanceof Anthropic.APIUserAbortError) {
        this.hooks.onEntry({ kind: "stopped", text: STOPPED, at: Date.now() });
      } else {
        this.hooks.onEntry({ kind: "error", text: describeError(error, connection), at: Date.now() });
      }
    } finally {
      this.working = false;
      // Said too late for this turn (it stopped or failed first): kept, so Retry answers it.
      const unanswered = this.takeSteering();
      if (unanswered.length > 0) this.messages.push({ role: "user", content: unanswered });
    }
  }
}

/** The message in an error reply shaped like the API's (`{error: {message}}`), as DenkoCut cloud sends them. */
function cloudSaid(error: unknown): string | null {
  if (!(error instanceof Anthropic.APIError)) return null;
  const body: unknown = error.error;
  if (typeof body !== "object" || body === null || !("error" in body)) return null;
  const inner: unknown = body.error;
  return typeof inner === "object" && inner !== null && "message" in inner && typeof inner.message === "string" ? inner.message : null;
}

function describeError(error: unknown, c: Connection): string {
  const service = serviceName(c.provider, c.baseURL);
  // Refused on the desktop side before anything was sent, such as a key saved for another address.
  const refused = refusalMessage(error);
  if (refused) {
    return refused;
  }
  if (c.provider === "denkocut") {
    const said = cloudSaid(error);
    if (error instanceof Anthropic.AuthenticationError) return "Your DenkoCut sign-in has ended. Sign in again from the account menu, then send again.";
    // Out of credits, today's limit, or no paid plan: the cloud says which, and what to do.
    if (error instanceof Anthropic.APIError && error.status === 402 && said) return said;
  }
  if (error instanceof Anthropic.AuthenticationError || error instanceof Anthropic.PermissionDeniedError) {
    return `${service} didn't accept the key. Save a new one from the menu at the top of this panel.`;
  }
  if (error instanceof Anthropic.NotFoundError) {
    return `${service} couldn't find ${c.model.name}. Check that the model is there, or choose another from the model menu. A local server also needs to be recent enough to support Anthropic's API.`;
  }
  if (error instanceof Anthropic.RateLimitError) {
    return `${service} is limiting requests right now. Wait a moment, then send again.`;
  }
  if (error instanceof Anthropic.APIConnectionError) {
    return c.provider === "local"
      ? `Nothing answered at ${hostOf(c.baseURL)}. Start the model server, then send again.`
      : `Couldn't reach ${service}. Check the internet connection, then send again.`;
  }
  if (error instanceof Anthropic.APIError) {
    return `${service} returned an error${error.status ? ` (${error.status})` : ""}: ${error.message}`;
  }
  return error instanceof Error ? error.message : String(error);
}
