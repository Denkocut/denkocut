// SPDX-License-Identifier: AGPL-3.0-only
// In a plain browser during development a recorded project answers instead
// of Tauri's invoke. The browser path is removed from production builds.

import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import type { ProviderId } from "../ai/providers";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/**
 * A URL the web view can load for a local file: Tauri's asset protocol in the
 * desktop app, the dev server's /__media route in the browser preview's live
 * mode, none otherwise.
 */
export function fileSrc(path: string): string | null {
  if (inTauri) {
    return convertFileSrc(path);
  }
  if (liveEngine) {
    return `/__media?path=${encodeURIComponent(path)}`;
  }
  return null;
}

let allowed = "";
let warned = false;
/** The grant asked for last, so a file can wait for it (see projectFilesAllowed). */
let granting: { project: string; key: string; done: Promise<void> } | null = null;

/**
 * Desktop app only: let the web view load this project's files through the
 * asset protocol, whose static scope is empty. The Rust side reads the
 * project itself and allows its folder (with the preview copies and the
 * graphics' pictures) and the media it uses from elsewhere, nothing more.
 * `files` only tells when to ask again: when the project or its media change. It never throws; if it fails,
 * the player can't load the files and says so, and it's logged once.
 */
export function allowProjectFiles(project: string, files: string[]): Promise<void> {
  if (!inTauri) return Promise.resolve();
  const key = [project, ...files].join("\n");
  if (key === allowed) return Promise.resolve();
  if (granting?.key === key) return granting.done;
  const done = invoke("allow_project_files", { project }).then(
    () => {
      allowed = key;
    },
    (error: unknown) => {
      if (!warned) {
        warned = true;
        console.warn("Couldn't let the preview read this project's files.", error);
      }
    },
  );
  granting = { project, key, done };
  return done;
}

/** Desktop app only: let the web view load the brand kit's font file (the engine names it). */
export function allowBrandFont(): Promise<void> {
  if (!inTauri) return Promise.resolve();
  return invoke("allow_brand_font").then(
    () => undefined,
    (error: unknown) => console.warn("Couldn't let the preview read the brand font.", error),
  );
}

/**
 * Resolves once the web view may load this project's files. A picture whose
 * URL is set before then fails to load and isn't tried again (a project just
 * opened shows its Media panel before its status has been read).
 */
export function projectFilesAllowed(project: string): Promise<void> {
  if (!inTauri) return Promise.resolve();
  if (granting?.project === project) return granting.done;
  return allowProjectFiles(project, []);
}

/**
 * Dev only: `?engine=live` in the browser preview sends engine commands to
 * the real CLI through the Vite dev server (see vite.config.ts), so changes
 * can be tried against real projects; `&open=<folder>` picks the project.
 */
const liveEngine = import.meta.env.DEV && !inTauri && typeof window !== "undefined" && new URLSearchParams(window.location.search).get("engine") === "live";

async function callLive(command: string, args: Record<string, unknown>): Promise<unknown> {
  if (command === "startup_folder") {
    return new URLSearchParams(window.location.search).get("open");
  }
  if (command === "project_stamp") {
    const response = await fetch(`/__stamp?project=${encodeURIComponent(String(args.project))}`);
    return response.text();
  }
  if (command !== "engine") {
    const { mockInvoke } = await import("../dev/mock");
    return mockInvoke(command, args);
  }
  const response = await fetch("/__engine", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(args) });
  const body: unknown = await response.json();
  const reply = body as { ok?: boolean; result?: unknown; error?: string };
  if (!reply.ok) {
    throw new Error(reply.error ?? "The engine failed.");
  }
  return reply.result;
}

export async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (import.meta.env.DEV && !inTauri) {
    if (liveEngine) {
      return (await callLive(command, args)) as T;
    }
    const { mockInvoke } = await import("../dev/mock");
    return (await mockInvoke(command, args)) as T;
  }
  return invoke<T>(command, args);
}

/**
 * A request the desktop side refused before sending it, such as a key saved
 * for another address. Its message is written for the person.
 */
export class AiRequestRefused extends Error {}

/**
 * The refusal's message when `error` is one, or wraps one (the SDK retries a
 * failed fetch, then wraps it in an APIConnectionError); null otherwise.
 */
export function refusalMessage(error: unknown): string | null {
  if (error instanceof AiRequestRefused) return error.message;
  const cause = error instanceof Error && "cause" in error ? error.cause : null;
  return cause instanceof AiRequestRefused ? cause.message : null;
}

/** What `ai_fetch` sends back on its channel, besides the body's raw chunks. */
const AiEvent = z.discriminatedUnion("type", [
  z.object({ type: z.literal("head"), status: z.number().int().min(200).max(599), headers: z.array(z.tuple([z.string(), z.string()])) }),
  z.object({ type: z.literal("end") }),
  z.object({ type: z.literal("error"), message: z.string() }),
]);

/** Statuses whose replies have no body (a Response can't be built with one). */
const NO_BODY = new Set([204, 205, 304]);

function desktopAiFetch(provider: ProviderId, input: string | URL | Request, init?: RequestInit): Promise<Response> {
  const signal = init?.signal ?? (input instanceof Request ? input.signal : null);
  if (signal?.aborted) {
    return Promise.reject(new DOMException("The request was aborted.", "AbortError"));
  }
  return new Promise<Response>((resolve, reject) => {
    let controller!: ReadableStreamDefaultController<Uint8Array>;
    let started: Promise<number> | null = null;
    let headed = false;
    let done = false;
    const cancelRequest = () => {
      void started?.then((id) => invoke("ai_fetch_cancel", { id })).catch(() => undefined);
    };
    const stop = () => {
      done = true;
      signal?.removeEventListener("abort", onAbort);
    };
    const fail = (error: Error) => {
      if (done) return;
      stop();
      if (headed) {
        controller.error(error);
      } else {
        reject(error);
      }
    };
    const onAbort = () => {
      fail(new DOMException("The request was aborted.", "AbortError"));
      cancelRequest();
    };
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        controller = c;
      },
      // The SDK stopped reading, e.g. a stream it abandoned.
      cancel() {
        stop();
        cancelRequest();
      },
    });
    const channel = new Channel<unknown>((message) => {
      if (done) return;
      if (message instanceof ArrayBuffer) {
        controller.enqueue(new Uint8Array(message));
        return;
      }
      const event = AiEvent.safeParse(message);
      if (!event.success) {
        fail(new TypeError("The desktop app sent a reply DenkoCut doesn't understand."));
        cancelRequest();
        return;
      }
      const data = event.data;
      if (data.type === "head") {
        headed = true;
        resolve(new Response(NO_BODY.has(data.status) ? null : body, { status: data.status, headers: data.headers }));
      } else if (data.type === "end") {
        stop();
        controller.close();
      } else {
        fail(new TypeError(data.message));
      }
    });
    signal?.addEventListener("abort", onAbort, { once: true });
    void (async () => {
      // Normalize whatever the SDK passed. The placeholder credentials it
      // adds are dropped here (and again on the Rust side, which attaches
      // the real key).
      const request = new Request(input, init);
      const headers: [string, string][] = [];
      request.headers.forEach((value, name) => {
        if (name !== "x-api-key" && name !== "authorization") {
          headers.push([name, value]);
        }
      });
      const text = request.method === "GET" || request.method === "HEAD" ? "" : await request.text();
      started = invoke<number>("ai_fetch", {
        request: { provider, url: request.url, method: request.method, headers, body: text === "" ? null : text },
        onEvent: channel,
      });
      await started;
    })().catch((error: unknown) => fail(new AiRequestRefused(error instanceof Error ? error.message : String(error))));
  });
}

/**
 * fetch for the AI services, bound to one service by `makeClient`. In the
 * desktop app every request goes out from the Rust side, which checks the
 * address and attaches the key from the keychain; the web view never holds
 * a key, and model servers on this computer answer without any CORS setup.
 * The browser preview gets recorded replies.
 */
export async function aiFetch(provider: ProviderId, input: string | URL | Request, init?: RequestInit): Promise<Response> {
  if (inTauri) {
    return desktopAiFetch(provider, input, init);
  }
  if (import.meta.env.DEV) {
    const { mockAiFetch } = await import("../dev/mock-ai");
    return mockAiFetch(input, init);
  }
  return fetch(input, init);
}
