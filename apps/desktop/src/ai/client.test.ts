// SPDX-License-Identifier: AGPL-3.0-only

import { describe, expect, it } from "vitest";
import { listModels, NotAnAiService } from "./client";

const answering = (body: string, type: string) => ({ fetch: () => Promise.resolve(new Response(body, { status: 200, headers: { "content-type": type } })), maxRetries: 0 });

describe("listModels", () => {
  it("reads a service's list of models", async () => {
    const models = await listModels("local", "http://127.0.0.1:1234", answering(JSON.stringify({ data: [{ id: "qwen3" }] }), "application/json"));
    expect(models.map((m) => m.id)).toEqual(["qwen3"]);
  });

  it("doesn't take any server that answers for an AI service", async () => {
    await expect(listModels("local", "http://127.0.0.1:8080", answering("<html>Welcome</html>", "text/html"))).rejects.toBeInstanceOf(NotAnAiService);
    await expect(listModels("local", "http://127.0.0.1:8080", answering(JSON.stringify({ ok: true }), "application/json"))).rejects.toBeInstanceOf(NotAnAiService);
  });
});
