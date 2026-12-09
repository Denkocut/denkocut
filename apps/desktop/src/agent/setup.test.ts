// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { defaultSettings, type AiSettings, type ProviderId } from "../ai/providers";
import { agentState, localAddress, openRouterModel, serviceAddress, whereItRuns } from "./setup";

const NO_KEYS: Record<ProviderId, boolean> = { anthropic: false, openrouter: false, local: false, custom: false, denkocut: false };

function using(provider: ProviderId, baseURL: string, model: string | null): AiSettings {
  const s = defaultSettings();
  s.active = provider;
  s.providers[provider] = { baseURL, model: model ? { id: model, name: model, price: null } : null };
  return s;
}

describe("agentState", () => {
  it("waits for the keychain before deciding", () => {
    expect(agentState(defaultSettings(), null, false)).toEqual({ kind: "checking" });
  });

  it("is first run when nothing was set up and Claude has no key", () => {
    expect(agentState(defaultSettings(), NO_KEYS, false)).toEqual({ kind: "first-run" });
  });

  it("is ready on first run when a Claude key is already there (environment)", () => {
    expect(agentState(defaultSettings(), { ...NO_KEYS, anthropic: true }, false)).toEqual({ kind: "ready" });
  });

  it("says the key is missing once a set-up service loses it", () => {
    expect(agentState(using("openrouter", "https://openrouter.ai/api", "openrouter/auto"), NO_KEYS, true)).toEqual({
      kind: "key-missing",
      provider: "openrouter",
    });
  });

  it("needs no key for a model on this computer, but needs the model", () => {
    expect(agentState(using("local", "http://localhost:11434", "qwen3:8b"), NO_KEYS, true)).toEqual({ kind: "ready" });
    expect(agentState(using("local", "http://localhost:11434", null), NO_KEYS, true)).toEqual({ kind: "incomplete", provider: "local" });
  });

  it("needs an address for a compatible service", () => {
    expect(agentState(using("custom", "", "m"), NO_KEYS, true)).toEqual({ kind: "incomplete", provider: "custom" });
    expect(agentState(using("custom", "https://ai.example.com", "m"), NO_KEYS, true)).toEqual({ kind: "ready" });
  });
});

describe("addresses", () => {
  it("accepts only this computer for a local server", () => {
    expect(localAddress("localhost:11500")).toEqual({ ok: true, baseURL: "http://localhost:11500", warning: null });
    expect(localAddress("http://127.0.0.1:8081/v1/")).toEqual({ ok: true, baseURL: "http://127.0.0.1:8081", warning: null });
    const remote = localAddress("192.168.1.20:11434");
    expect(remote.ok).toBe(false);
    expect(!remote.ok && remote.problem).toContain("isn't this computer");
    expect(localAddress("  ").ok).toBe(false);
  });

  it("takes any web address for a compatible service, warning about plain http elsewhere", () => {
    expect(serviceAddress("ai.example.com/")).toEqual({ ok: true, baseURL: "https://ai.example.com", warning: null });
    const plain = serviceAddress("http://10.0.0.5:4000");
    expect(plain.ok && plain.warning).toContain("isn't encrypted");
    expect(serviceAddress("http://localhost:4000")).toEqual({ ok: true, baseURL: "http://localhost:4000", warning: null });
    expect(serviceAddress("").ok).toBe(false);
    expect(serviceAddress("https://").ok).toBe(false);
  });
});

describe("labels", () => {
  it("says where each service runs", () => {
    expect(whereItRuns("anthropic", "https://api.anthropic.com")).toBe("Anthropic, your key");
    expect(whereItRuns("local", "http://localhost:1234")).toBe("On this computer, free");
    expect(whereItRuns("custom", "https://ai.example.com")).toBe("ai.example.com");
  });

  it("lets OpenRouter pick when no model is typed", () => {
    expect(openRouterModel("  ")).toBe("openrouter/auto");
    expect(openRouterModel(" moonshotai/kimi-k2 ")).toBe("moonshotai/kimi-k2");
  });
});
