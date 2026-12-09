// SPDX-License-Identifier: AGPL-3.0-only
// Keys are never seen here: only whether one is saved.

import { DEFAULT_BASE, hostOf, isThisComputer, isUnencrypted, normalizeBase, PROVIDERS, type AiSettings, type ProviderId } from "../ai/providers";

export type AgentKind = "claude" | "codex" | "openrouter" | "local" | "compat";

/** Codex brings its own. */
export const KIND_PROVIDER: Record<Exclude<AgentKind, "codex">, ProviderId> = {
  claude: "anthropic",
  openrouter: "openrouter",
  local: "local",
  compat: "custom",
};

export function kindOf(provider: ProviderId): Exclude<AgentKind, "codex"> {
  switch (provider) {
    case "anthropic":
    case "denkocut":
      return "claude";
    case "openrouter":
      return "openrouter";
    case "local":
      return "local";
    case "custom":
      return "compat";
  }
}

export type AgentState =
  /** Still asking the keychain. */
  | { kind: "checking" }
  | { kind: "ready" }
  | { kind: "first-run" }
  | { kind: "key-missing"; provider: ProviderId }
  | { kind: "incomplete"; provider: ProviderId };

/**
 * `saved` is whether AI settings were ever saved here; a key in the
 * environment (ANTHROPIC_API_KEY) makes the default ready on first run.
 */
export function agentState(settings: AiSettings, keys: Record<ProviderId, boolean> | null, saved: boolean): AgentState {
  if (!keys) return { kind: "checking" };
  const provider = settings.active;
  const setting = settings.providers[provider];
  const keyMissing = PROVIDERS[provider].key === "required" && !keys[provider];
  const incomplete = setting.model === null || (provider === "custom" && !setting.baseURL);
  if (!keyMissing && !incomplete) return { kind: "ready" };
  if (!saved) return { kind: "first-run" };
  return keyMissing ? { kind: "key-missing", provider } : { kind: "incomplete", provider };
}

export function whereItRuns(provider: ProviderId, baseURL: string): string {
  switch (provider) {
    case "anthropic":
      return "Anthropic, your key";
    case "openrouter":
      return "OpenRouter, your key";
    case "local":
      return "On this computer, free";
    case "custom":
      return hostOf(baseURL) || "Compatible service";
    case "denkocut":
      return "DenkoCut AI";
  }
}

export type Address = { ok: true; baseURL: string; warning: string | null } | { ok: false; problem: string };

/** Requests for it only go to this computer, so any other address is turned away. */
export function localAddress(input: string): Address {
  const baseURL = normalizeBase(input, true);
  if (!baseURL) return { ok: false, problem: "Enter the address the server listens on, such as localhost:11500." };
  if (!validUrl(baseURL)) return { ok: false, problem: "Enter an address such as localhost:11500." };
  if (!isThisComputer(baseURL)) {
    return { ok: false, problem: `${hostOf(baseURL)} isn't this computer. Use a model server running on this computer.` };
  }
  return { ok: true, baseURL, warning: null };
}

/** Plain http to another machine works, with a warning. */
export function serviceAddress(input: string): Address {
  const baseURL = normalizeBase(input, false);
  if (!baseURL) return { ok: false, problem: "Enter the service's address, such as https://ai.example.com." };
  if (!validUrl(baseURL)) return { ok: false, problem: "Enter a web address, such as https://ai.example.com." };
  const warning = isUnencrypted(baseURL) ? "This address isn't encrypted, so your key and words travel in the open. Use https if the service offers it." : null;
  return { ok: true, baseURL, warning };
}

function validUrl(value: string): boolean {
  try {
    const url = new URL(value);
    return (url.protocol === "http:" || url.protocol === "https:") && url.hostname !== "";
  } catch {
    return false;
  }
}

/** Left empty, OpenRouter picks one per request. */
export function openRouterModel(typed: string): string {
  return typed.trim() || OPENROUTER_AUTO;
}

export const OPENROUTER_AUTO = "openrouter/auto";

export const LOCAL_APPS = [
  { id: "ollama", name: "Ollama", baseURL: DEFAULT_BASE.local, fix: "Open Ollama, then try again." },
  { id: "lmstudio", name: "LM Studio", baseURL: "http://localhost:1234", fix: "Start the server in LM Studio, then try again." },
  { id: "llamacpp", name: "llama.cpp", baseURL: "http://localhost:8080", fix: "Start llama-server, then try again." },
] as const;

export type LocalAppId = (typeof LOCAL_APPS)[number]["id"] | "address";
