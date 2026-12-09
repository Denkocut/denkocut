// SPDX-License-Identifier: AGPL-3.0-only
// Browser preview only (see lib/bridge.ts). The model lists are illustrative
// entries in each service's format, not its real catalogue. In the preview,
// Ollama is "running" and nothing else on this computer is.

const wait = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

const tools = ["tools", "tool_choice", "max_tokens"];

const OPENROUTER = [
  { id: "moonshotai/kimi-k2", name: "MoonshotAI: Kimi K2", pricing: { prompt: "0.0000006", completion: "0.0000025" }, supported_parameters: tools },
  { id: "qwen/qwen3-235b-a22b-2507", name: "Qwen: Qwen3 235B A22B", pricing: { prompt: "0.00000013", completion: "0.0000006" }, supported_parameters: tools },
  { id: "z-ai/glm-4.6", name: "Z.AI: GLM 4.6", pricing: { prompt: "0.0000006", completion: "0.0000022" }, supported_parameters: tools },
  { id: "deepseek/deepseek-chat-v3.1", name: "DeepSeek: DeepSeek V3.1", pricing: { prompt: "0.0000002", completion: "0.0000008" }, supported_parameters: tools },
  { id: "openai/gpt-oss-120b", name: "OpenAI: gpt-oss-120b", pricing: { prompt: "0.00000005", completion: "0.00000025" }, supported_parameters: tools },
  { id: "meta-llama/llama-3.3-70b-instruct", name: "Meta: Llama 3.3 70B Instruct", pricing: { prompt: "0.00000013", completion: "0.0000004" }, supported_parameters: tools },
  { id: "meta-llama/llama-3.3-70b-instruct:free", name: "Meta: Llama 3.3 70B Instruct (free)", pricing: { prompt: "0", completion: "0" }, supported_parameters: tools },
  { id: "mistralai/mistral-small-3.2-24b-instruct", name: "Mistral: Mistral Small 3.2 24B", pricing: { prompt: "0.00000005", completion: "0.0000001" }, supported_parameters: tools },
  { id: "anthropic/claude-sonnet-5.5", name: "Anthropic: Claude Sonnet 5.5", pricing: { prompt: "0.000002", completion: "0.00001" }, supported_parameters: tools },
  { id: "openrouter/auto", name: "Auto Router", pricing: { prompt: "-1", completion: "-1" }, supported_parameters: tools },
  { id: "example/no-tools", name: "Example: a model without tools", pricing: { prompt: "0.0000001", completion: "0.0000001" }, supported_parameters: ["max_tokens"] },
];

const OLLAMA = ["qwen3:8b", "gpt-oss:20b", "llama3.1:8b"].map((id) => ({ id, object: "model", created: 1760000000, owned_by: "library" }));

function models(url: URL): Response {
  if (url.host === "openrouter.ai") {
    return json({ data: OPENROUTER });
  }
  if (url.host === "localhost:11434" || url.host === "127.0.0.1:11434") {
    return json({ object: "list", data: OLLAMA });
  }
  if (url.host === "api.anthropic.com") {
    return json({ data: [], has_more: false, first_id: null, last_id: null });
  }
  // Nothing else answers in the preview.
  throw new TypeError("Failed to fetch");
}

let replies = 0;

interface MessageBody {
  model?: string;
  stream?: boolean;
  system?: unknown;
  messages?: { role: string; content: unknown }[];
}

type Block = { type: "text"; text: string } | { type: "tool_use"; id: string; name: string; input: Record<string, unknown> };

const isToolResults = (m: { role: string; content: unknown }) =>
  m.role === "user" && Array.isArray(m.content) && m.content.some((b: unknown) => typeof b === "object" && b !== null && "type" in b && b.type === "tool_result");

/** `round` counts the tool results since the person's last message. */
function scripted(round: number, model: string): { content: Block[]; stop: string } {
  const id = `toolu_preview_${replies}`;
  if (round === 0) {
    return {
      content: [
        { type: "text", text: "I'll check the project and read the transcript first." },
        { type: "tool_use", id: `${id}a`, name: "status", input: {} },
        { type: "tool_use", id: `${id}b`, name: "transcript", input: {} },
      ],
      stop: "tool_use",
    };
  }
  if (round === 1) {
    return { content: [{ type: "tool_use", id, name: "clean", input: {} }], stop: "tool_use" };
  }
  return {
    content: [
      {
        type: "text",
        // Written the way agents write (Markdown), so the preview shows replies formatted.
        text: `This is the **browser preview**, so no model is running here. In the desktop app, ${model}:\n\n- reads the transcript\n- proposes changes like these, each with its reason\n- leaves them in Changes until you \`accept\` them`,
      },
    ],
    stop: "end_turn",
  };
}

/** When stills from this video aren't allowed it says so, which is where the app asks the person. */
function lookAtPicture(messages: { role: string; content: unknown }[], round: number): { content: Block[]; stop: string } | null {
  const asked = [...messages].reverse().find((m) => m.role === "user" && !isToolResults(m));
  const text = typeof asked?.content === "string" ? asked.content : Array.isArray(asked?.content) ? asked.content.map((b: { text?: unknown }) => (typeof b.text === "string" ? b.text : "")).join("") : "";
  if (!/\b(wave|waves|door|shot|shots|picture|see|stills)\b/i.test(text)) return null;
  if (round === 0) {
    return { content: [{ type: "text", text: "I'll look at the shots." }, { type: "tool_use", id: `toolu_preview_${replies}`, name: "shots", input: {} }], stop: "tool_use" };
  }
  const allowed = /stills_allowed[^a-z]*true/.test(JSON.stringify(messages[messages.length - 1]?.content ?? ""));
  return {
    content: [
      {
        type: "text",
        text: allowed
          ? "This is the **browser preview**, so there are no real stills to look at. In the desktop app I'd now find the moments in the stills and propose the cut."
          : "I can't see the picture yet: stills from this video aren't allowed to leave your computer. If you allow them, I'll find those moments and propose the cut.",
      },
    ],
    stop: "end_turn",
  };
}

/** "Ask the agent to fix it" from the Review tab (panels/review/comments.ts, fixPrompt). */
function reviewFix(messages: { role: string; content: unknown }[], round: number): { content: Block[]; stop: string } | null {
  const asked = [...messages].reverse().find((m) => m.role === "user" && !isToolResults(m));
  const text = typeof asked?.content === "string" ? asked.content : Array.isArray(asked?.content) ? asked.content.map((b: { text?: unknown }) => (typeof b.text === "string" ? b.text : "")).join("") : "";
  const where = /\(clip (m\d+)(?:, ([\d.]+)–([\d.]+) s| at ([\d.]+) s)\)/.exec(text);
  const credit = /Start each proposal’s reason with “([^”]+)”/.exec(text)?.[1];
  const note = /: “([^\n]*)”\n/.exec(text)?.[1];
  if (!/left a review comment/.test(text) || !where || !credit) return null;
  if (round > 0) {
    return { content: [{ type: "text", text: "I proposed one change for that comment. It’s waiting in Changes for you to review." }], stop: "end_turn" };
  }
  const from = Number(where[2] ?? where[4]);
  const to = where[3] ? Number(where[3]) : from + 0.3;
  return {
    content: [
      { type: "text", text: "I’ll propose a change for that note." },
      { type: "tool_use", id: `toolu_preview_${replies}`, name: "cut", input: { media: where[1], from, to, reason: `${credit} “${note ?? ""}”` } },
    ],
    stop: "tool_use",
  };
}

function message(body: MessageBody): Response {
  replies += 1;
  const messages = body.messages ?? [];
  let round = 0;
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (!m || m.role !== "user") continue;
    if (!isToolResults(m)) break;
    round += 1;
  }
  const { content, stop } = reviewFix(messages, round) ?? lookAtPicture(messages, round) ?? scripted(round, body.model ?? "the model");
  const usage = { input_tokens: 1800, output_tokens: stop === "end_turn" ? 70 : 25, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 };
  const base = { id: `msg_preview_${replies}`, type: "message", role: "assistant", model: body.model ?? "preview", stop_sequence: null, usage };
  if (body.stream) {
    return sse(base, content, stop);
  }
  return json({ ...base, content, stop_reason: stop });
}

/** The same reply as server-sent events, a few words at a time, the way the Messages API streams. */
function sse(base: Record<string, unknown>, content: Block[], stop: string, pace = 45): Response {
  const events: unknown[] = [{ type: "message_start", message: { ...base, content: [], stop_reason: null } }];
  content.forEach((block, index) => {
    if (block.type === "text") {
      events.push({ type: "content_block_start", index, content_block: { type: "text", text: "" } });
      for (const piece of block.text.match(/\S+\s*/g) ?? []) {
        events.push({ type: "content_block_delta", index, delta: { type: "text_delta", text: piece } });
      }
    } else {
      events.push({ type: "content_block_start", index, content_block: { ...block, input: {} } });
      events.push({ type: "content_block_delta", index, delta: { type: "input_json_delta", partial_json: JSON.stringify(block.input) } });
    }
    events.push({ type: "content_block_stop", index });
  });
  events.push({ type: "message_delta", delta: { stop_reason: stop, stop_sequence: null }, usage: base.usage });
  events.push({ type: "message_stop" });
  const encoder = new TextEncoder();
  let timer = 0;
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      let i = 0;
      const next = () => {
        const event = events[i++] as { type: string } | undefined;
        if (!event) {
          controller.close();
          return;
        }
        controller.enqueue(encoder.encode(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`));
        timer = window.setTimeout(next, event.type === "content_block_delta" ? pace : 10);
      };
      next();
    },
    cancel() {
      window.clearTimeout(timer);
    },
  });
  return new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } });
}

export async function mockAiFetch(input: string | URL | Request, init?: RequestInit): Promise<Response> {
  const url = new URL(input instanceof Request ? input.url : String(input));
  await wait(url.pathname.endsWith("/v1/messages") ? 700 : 400);
  if (init?.signal?.aborted) {
    throw new DOMException("The request was aborted.", "AbortError");
  }
  if (url.pathname.endsWith("/v1/models")) {
    return models(url);
  }
  if (url.pathname.endsWith("/v1/messages")) {
    if (!url.host.startsWith("localhost") && !url.host.startsWith("127.0.0.1") && url.host !== "api.anthropic.com" && url.host !== "openrouter.ai") {
      throw new TypeError("Failed to fetch");
    }
    const body: unknown = typeof init?.body === "string" ? JSON.parse(init.body) : {};
    return message(typeof body === "object" && body !== null ? body : {});
  }
  return json({ type: "error", error: { type: "not_found_error", message: "Not found" } }, 404);
}
