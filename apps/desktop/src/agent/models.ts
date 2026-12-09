// SPDX-License-Identifier: AGPL-3.0-only
// Claude Code and Codex report which models this person can use and their
// default (nothing is spent). A list is kept for the session; one that failed
// is read again next time.

import { invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import { listModels } from "../ai/client";
import { CLAUDE_MODELS, type AiSettings, type ModelChoice } from "../ai/providers";
import { inTauri } from "../lib/bridge";
import { loadCliDefault, saveCliDefault } from "../lib/prefs";
import { providerOf, type Agent } from "./agents";

export interface ModelOption {
  /** null follows the CLI's default. */
  id: string | null;
  name: string;
  hint?: string;
  /** The model a default option stands for ("claude-opus-5-5"), so choosing it by id shows as the same one. */
  model?: string;
  choice?: ModelChoice;
}

const UNKNOWN_DEFAULT: ModelOption = { id: null, name: "Default" };

const CliModels = z.array(z.object({ id: z.string(), name: z.string(), description: z.string(), default: z.boolean() }));

const lists = new Map<string, Promise<ModelOption[]>>();

function cached(key: string, read: () => Promise<ModelOption[]>): Promise<ModelOption[]> {
  let list = lists.get(key);
  if (!list) {
    list = read();
    lists.set(key, list);
    list.catch(() => lists.delete(key));
  }
  return list;
}

/** Its default first, standing for "no model passed". */
export function cliModelOptions(listed: z.infer<typeof CliModels>): ModelOption[] {
  const options = listed.map((m): ModelOption => (m.default ? { id: null, model: m.id, name: m.name, hint: "Default" } : { id: m.id, name: m.name, hint: m.description || undefined }));
  const byDefault = options.find((o) => o.id === null);
  return [byDefault ?? UNKNOWN_DEFAULT, ...options.filter((o) => o !== byDefault)];
}

async function cliOptions(runtime: "claude" | "codex"): Promise<ModelOption[]> {
  const listed = inTauri ? CliModels.parse(await invoke("cli_agent_models", { runtime })) : [];
  const fallback = runtime === "claude" ? CLAUDE_MODELS.map((m) => ({ id: m.id, name: m.name.replace(/^Claude /, "") })) : [];
  if (listed.length === 0) return [UNKNOWN_DEFAULT, ...fallback];
  const options = cliModelOptions(listed);
  if (options[0] !== UNKNOWN_DEFAULT) saveCliDefault(runtime, options[0]!.name);
  return options;
}

export function modelOptions(agent: Agent, settings: AiSettings): Promise<ModelOption[]> {
  if (agent.runtime === "claude-chat") return cached("claude", () => cliOptions("claude"));
  if (agent.runtime === "codex-chat") return cached("codex", () => cliOptions("codex"));
  const provider = providerOf(agent.runtime);
  if (!provider) return Promise.resolve([]);
  if (provider === "anthropic") {
    return Promise.resolve(CLAUDE_MODELS.map((m) => ({ id: m.id, name: m.name, hint: m.hint, choice: m })));
  }
  const baseURL = settings.providers[provider].baseURL;
  return cached(`${provider}|${baseURL}`, async () =>
    (await listModels(provider, baseURL, { timeout: 15_000, maxRetries: 0 })).map((m) => ({ id: m.id, name: m.name, choice: m })),
  );
}

export function forgetModelOptions(agent: Agent, settings: AiSettings): void {
  const provider = providerOf(agent.runtime);
  if (agent.runtime === "claude-chat") lists.delete("claude");
  else if (agent.runtime === "codex-chat") lists.delete("codex");
  else if (provider) lists.delete(`${provider}|${settings.providers[provider].baseURL}`);
}

export function isCurrent(option: ModelOption, agent: Agent): boolean {
  const current = agent.model ?? null;
  return option.id === current || (option.id === null && option.model !== undefined && option.model === current);
}

/**
 * With no model chosen, the CLI's default by name: from its list once read,
 * else the one it named last time.
 */
export function modelLabel(agent: Agent, settings: AiSettings, options?: ModelOption[]): string {
  const known = options?.find((o) => isCurrent(o, agent));
  if (known) return known.name.replace(/^Claude /, "");
  if (!agent.model) {
    const runtime = agent.runtime === "claude-chat" ? "claude" : agent.runtime === "codex-chat" ? "codex" : null;
    return (runtime && loadCliDefault(runtime)) || UNKNOWN_DEFAULT.name;
  }
  const claude = CLAUDE_MODELS.find((m) => m.id === agent.model);
  if (claude) return claude.name.replace(/^Claude /, "");
  const provider = providerOf(agent.runtime);
  const chosen = provider ? settings.providers[provider].model : null;
  return chosen?.id === agent.model ? chosen.name : agent.model;
}
