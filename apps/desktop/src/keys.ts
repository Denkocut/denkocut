// SPDX-License-Identifier: AGPL-3.0-only
// AI service keys live in the operating system's keychain, one entry per
// service, and stay on the Rust side: the web view can save or remove a key
// and ask whether one exists, but never read it back. Requests get the key
// attached on the Rust side (see aiFetch in lib/bridge.ts).

import type { ProviderId } from "./ai/providers";
import type { SpeechService } from "./engine/transcription";
import { call } from "./lib/bridge";

/** An AI service, or a speech service whose key the engine reads to transcribe. */
type KeyedService = ProviderId | SpeechService;

/** Whether the service has a key in the keychain (or the environment). */
export async function hasApiKey(provider: KeyedService): Promise<boolean> {
  return (await call<unknown>("has_api_key", { provider })) === true;
}

/** The other service's key is tied to the origin of `baseURL` and is only ever sent there. */
export async function saveApiKey(provider: KeyedService, key: string, baseURL?: string): Promise<void> {
  await call("set_api_key", { provider, key, baseUrl: baseURL ?? null });
}

export async function clearApiKey(provider: KeyedService): Promise<void> {
  await call("clear_api_key", { provider });
}
