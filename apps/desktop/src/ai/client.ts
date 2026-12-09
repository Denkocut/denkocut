// SPDX-License-Identifier: AGPL-3.0-only

import Anthropic from "@anthropic-ai/sdk";
import { z } from "zod";
import { aiFetch } from "../lib/bridge";
import { FREE, type ModelChoice, type Price, type ProviderId } from "./providers";

interface ClientOptions {
  timeout?: number;
  maxRetries?: number;
}

/**
 * The key never reaches the web view: `aiFetch` checks where each request
 * goes and attaches the key from the keychain. The SDK gets a placeholder,
 * dropped before anything is sent.
 */
export function makeClient(provider: ProviderId, baseURL: string, options: ClientOptions = {}): Anthropic {
  return new Anthropic({
    baseURL,
    apiKey: "keychain",
    authToken: null,
    dangerouslyAllowBrowser: true,
    fetch: (input: string | URL | Request, init?: RequestInit) => aiFetch(provider, input, init),
    ...options,
  });
}

// Anthropic returns display_name; OpenRouter name, prices per token and
// supported parameters; local servers only the id.
const ListedModel = z.object({
  id: z.string().min(1),
  name: z.string().optional(),
  display_name: z.string().optional(),
  pricing: z
    .object({
      prompt: z.string(),
      completion: z.string(),
      input_cache_read: z.string().optional(),
      input_cache_write: z.string().optional(),
    })
    .optional(),
  supported_parameters: z.array(z.string()).optional(),
});

function listedPrice(pricing: z.infer<typeof ListedModel>["pricing"]): Price | null {
  if (!pricing) {
    return null;
  }
  const input = Number(pricing.prompt);
  const output = Number(pricing.completion);
  // OpenRouter lists a negative price for routers whose price varies.
  if (!Number.isFinite(input) || !Number.isFinite(output) || input < 0 || output < 0) {
    return null;
  }
  const cacheRead = Number(pricing.input_cache_read ?? pricing.prompt);
  const cacheWrite = Number(pricing.input_cache_write ?? pricing.prompt);
  return {
    input,
    output,
    cacheRead: Number.isFinite(cacheRead) && cacheRead >= 0 ? cacheRead : input,
    cacheWrite: Number.isFinite(cacheWrite) && cacheWrite >= 0 ? cacheWrite : input,
  };
}

/** Something answered at the address, but not with a list of models. */
export class NotAnAiService extends Error {}

const ModelList = z.object({ data: z.array(z.unknown()) });

/** OpenRouter's list is cut to models that can use tools, because the agent edits through tools. */
export async function listModels(provider: ProviderId, baseURL: string, options: ClientOptions = {}): Promise<ModelChoice[]> {
  const client = makeClient(provider, baseURL, options);
  const response = await client.models.list({ limit: 1000 }).asResponse();
  const list = ModelList.safeParse(await response.json().catch(() => null));
  if (!list.success) throw new NotAnAiService("That address answered, but not as an AI service.");
  const entries = list.data.data;
  const models: ModelChoice[] = [];
  for (const entry of entries) {
    const parsed = ListedModel.safeParse(entry);
    if (!parsed.success) {
      continue;
    }
    const m = parsed.data;
    if (m.supported_parameters && !m.supported_parameters.includes("tools")) {
      continue;
    }
    models.push({
      id: m.id,
      name: m.display_name ?? m.name ?? m.id,
      price: provider === "local" ? FREE : listedPrice(m.pricing),
    });
  }
  return models;
}
