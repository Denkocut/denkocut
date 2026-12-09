// SPDX-License-Identifier: AGPL-3.0-only
// Every service is reached through the official Anthropic SDK: the others
// through their Anthropic-compatible endpoints.

import { z } from "zod";

export type ProviderId = "anthropic" | "openrouter" | "local" | "custom" | "denkocut";

export const PROVIDER_IDS: ProviderId[] = ["anthropic", "openrouter", "local", "custom", "denkocut"];

/** Dollars per token. */
export interface Price {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  /** Higher rates once a prompt is longer than `tokens` (Claude Haiku 5.5). */
  long?: { tokens: number; input: number; output: number };
}

export interface ModelChoice {
  id: string;
  name: string;
  /** Null when the service doesn't publish a price. */
  price: Price | null;
}

export interface ProviderSetting {
  baseURL: string;
  model: ModelChoice | null;
}

export interface AiSettings {
  active: ProviderId;
  providers: Record<ProviderId, ProviderSetting>;
}

/** The key stays in the keychain, on the Rust side. */
export interface Connection {
  provider: ProviderId;
  baseURL: string;
  model: ModelChoice;
}

export const FREE: Price = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };

const PER_MILLION = 1e-6;

function perToken(input: number, output: number, cacheRead: number, cacheWrite: number): Price {
  return { input: input * PER_MILLION, output: output * PER_MILLION, cacheRead: cacheRead * PER_MILLION, cacheWrite: cacheWrite * PER_MILLION };
}

const OPUS: ModelChoice = { id: "claude-opus-5-5", name: "Claude Opus 5.5", price: perToken(4, 20, 0.2, 5) };

/** Anthropic's published prices. */
export const CLAUDE_MODELS: (ModelChoice & { hint: string })[] = [
  { ...OPUS, hint: "The default" },
  { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5", hint: "Costs half as much", price: perToken(2, 10, 0.1, 2.5) },
  {
    id: "claude-haiku-5-5",
    name: "Claude Haiku 5.5",
    hint: "The fastest and cheapest",
    price: { ...perToken(0.1, 0.5, 0.01, 0.125), long: { tokens: 100_000, input: 0.5 * PER_MILLION, output: 2.5 * PER_MILLION } },
  },
  { id: "claude-fable-5-2", name: "Claude Fable 5.2", hint: "The most capable, at twice the price", price: perToken(8, 40, 0.2, 10) },
];

/** At their default addresses. */
export const LOCAL_SERVERS = [
  { name: "Ollama", baseURL: "http://localhost:11434", start: "Open Ollama, then check again." },
  { name: "LM Studio", baseURL: "http://localhost:1234", start: "Start the server in LM Studio, then check again." },
  { name: "llama.cpp", baseURL: "http://localhost:8080", start: "Run llama-server with a model, then check again." },
] as const;

interface ProviderInfo {
  label: string;
  about: string;
  key: "required" | "optional";
  keyHint: string;
  keyPlaceholder: string;
}

export const PROVIDERS: Record<ProviderId, ProviderInfo> = {
  anthropic: {
    label: "Claude",
    about: "Anthropic's models, on your own API key.",
    key: "required",
    keyHint: "Create a key at console.anthropic.com.",
    keyPlaceholder: "sk-ant-…",
  },
  openrouter: {
    label: "OpenRouter",
    about: "One key for models from many labs, open-source ones included.",
    key: "required",
    keyHint: "Create a key at openrouter.ai/keys.",
    keyPlaceholder: "sk-or-…",
  },
  local: {
    label: "Your computer",
    about: "An open-source model running in Ollama, LM Studio or llama.cpp.",
    key: "optional",
    keyHint: "Only if your server asks for one.",
    keyPlaceholder: "Optional",
  },
  custom: {
    label: "Other service",
    about: "Any service with an Anthropic-compatible API, such as your company's gateway.",
    key: "optional",
    keyHint: "If the service needs one.",
    keyPlaceholder: "API key",
  },
  // Its "key" is the DenkoCut sign-in: has_api_key answers whether someone is signed in.
  denkocut: {
    label: "DenkoCut AI",
    about: "Claude, paid from your DenkoCut account, without an API key.",
    key: "required",
    keyHint: "Sign in to DenkoCut.",
    keyPlaceholder: "",
  },
};

export const DEFAULT_BASE: Record<ProviderId, string> = {
  anthropic: "https://api.anthropic.com",
  openrouter: "https://openrouter.ai/api",
  local: "http://localhost:11434",
  custom: "",
  // A stand-in: the desktop side sends DenkoCut AI requests to DenkoCut cloud's real address.
  denkocut: "https://denkocut.invalid",
};

export function defaultSettings(): AiSettings {
  return {
    active: "anthropic",
    providers: {
      anthropic: { baseURL: DEFAULT_BASE.anthropic, model: OPUS },
      openrouter: { baseURL: DEFAULT_BASE.openrouter, model: null },
      local: { baseURL: DEFAULT_BASE.local, model: null },
      custom: { baseURL: DEFAULT_BASE.custom, model: null },
      denkocut: { baseURL: DEFAULT_BASE.denkocut, model: null },
    },
  };
}

const PriceSchema = z.object({
  input: z.number(),
  output: z.number(),
  cacheRead: z.number(),
  cacheWrite: z.number(),
  long: z.object({ tokens: z.number(), input: z.number(), output: z.number() }).optional(),
});
const ModelSchema = z.object({ id: z.string().min(1), name: z.string().min(1), price: PriceSchema.nullable() });
const SettingSchema = z.object({ baseURL: z.string(), model: ModelSchema.nullable() });
const SettingsSchema = z.object({
  active: z.enum(["anthropic", "openrouter", "local", "custom", "denkocut"]),
  providers: z.object({
    anthropic: SettingSchema,
    openrouter: SettingSchema,
    local: SettingSchema,
    custom: SettingSchema,
    // Settings saved before DenkoCut AI have none.
    denkocut: SettingSchema.default({ baseURL: "", model: null }),
  }),
});

export function parseSettings(raw: unknown): AiSettings {
  const parsed = SettingsSchema.safeParse(raw);
  if (!parsed.success) {
    return defaultSettings();
  }
  const settings: AiSettings = parsed.data;
  // Claude prices come from this file, never from storage.
  const claude = CLAUDE_MODELS.find((m) => m.id === settings.providers.anthropic.model?.id);
  settings.providers.anthropic = {
    baseURL: DEFAULT_BASE.anthropic,
    model: claude ? { id: claude.id, name: claude.name, price: claude.price } : OPUS,
  };
  settings.providers.openrouter.baseURL = DEFAULT_BASE.openrouter;
  settings.providers.denkocut.baseURL = DEFAULT_BASE.denkocut;
  return settings;
}

/** Without `/v1`, because the SDK adds `/v1/messages` itself. */
export function normalizeBase(address: string, local: boolean): string {
  let value = address.trim();
  if (!value) {
    return "";
  }
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(value)) {
    value = `${local ? "http" : "https"}://${value}`;
  }
  value = value.replace(/\/+$/, "");
  return value.replace(/\/v1$/, "");
}

export function hostOf(baseURL: string): string {
  try {
    return new URL(baseURL).host;
  } catch {
    return baseURL;
  }
}

export function isThisComputer(baseURL: string): boolean {
  try {
    const host = new URL(baseURL).hostname;
    return host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host === "::1";
  } catch {
    return false;
  }
}

/** Plain http to another machine: keys and words travel unencrypted. */
export function isUnencrypted(baseURL: string): boolean {
  try {
    return new URL(baseURL).protocol === "http:" && !isThisComputer(baseURL);
  } catch {
    return false;
  }
}

export function whereWordsGo(provider: ProviderId, baseURL: string): string {
  switch (provider) {
    case "anthropic":
      return "Your brief and the transcript go to Anthropic. Your footage stays on this computer.";
    case "openrouter":
      return "Your brief and the transcript go to OpenRouter and the lab that runs the model. Your footage stays on this computer.";
    case "local":
      return isThisComputer(baseURL)
        ? "Free, and nothing leaves this computer."
        : `Your brief and the transcript go to the server at ${hostOf(baseURL)}. Your footage stays on this computer.`;
    case "custom":
      return baseURL
        ? `Your brief and the transcript go to ${hostOf(baseURL)}. Your footage stays on this computer.`
        : "Your brief and the transcript go to the service you enter. Your footage stays on this computer.";
    case "denkocut":
      return "Your brief and the transcript go through DenkoCut cloud to Anthropic. Your footage stays on this computer.";
  }
}

export function serviceName(provider: ProviderId, baseURL: string): string {
  switch (provider) {
    case "anthropic":
      return "Anthropic";
    case "openrouter":
      return "OpenRouter";
    case "local": {
      const known = LOCAL_SERVERS.find((s) => s.baseURL === baseURL);
      return known ? known.name : `The server at ${hostOf(baseURL)}`;
    }
    case "custom":
      return hostOf(baseURL) || "The service";
    case "denkocut":
      return "DenkoCut AI";
  }
}

function amount(perMillion: number): string {
  if (perMillion === 0) {
    return "$0";
  }
  if (Number.isInteger(perMillion)) {
    return `$${perMillion}`;
  }
  return perMillion < 0.01 ? "under $0.01" : `$${perMillion.toFixed(2)}`;
}

/** Per million tokens, in and out. */
export function priceLabel(price: Price | null): string {
  if (!price) {
    return "Price not listed";
  }
  if (price.input === 0 && price.output === 0) {
    return "Free";
  }
  return `${amount(price.input / PER_MILLION)} / ${amount(price.output / PER_MILLION)}`;
}

export interface Usage {
  input_tokens: number;
  output_tokens: number;
  cache_read_input_tokens?: number | null;
  cache_creation_input_tokens?: number | null;
}

/** Dollars. */
export function costOf(usage: Usage, price: Price | null): number | null {
  if (!price) {
    return null;
  }
  // Compatible servers sometimes leave counts out.
  const input = usage.input_tokens || 0;
  const output = usage.output_tokens || 0;
  const read = usage.cache_read_input_tokens || 0;
  const write = usage.cache_creation_input_tokens || 0;
  const long = price.long && input + read + write > price.long.tokens ? price.long : null;
  return input * (long?.input ?? price.input) + output * (long?.output ?? price.output) + read * price.cacheRead + write * price.cacheWrite;
}

/** Switching it starts a new conversation. */
export function connectionId(provider: ProviderId, setting: ProviderSetting): string {
  return `${provider}|${setting.baseURL}|${setting.model?.id ?? ""}`;
}
