// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createRefresher, failureKind, type Outcome } from "./scopes";

describe("createRefresher", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  function setup() {
    const load = vi.fn(async (at: number) => `frame at ${at}`);
    const done = vi.fn<(o: Outcome<string>) => void>();
    return { load, done, r: createRefresher(200, load, done) };
  }

  it("asks once the playhead has rested for the delay, for the last place only", async () => {
    const { load, done, r } = setup();
    // Scrubbing: three moves inside the wait.
    r.request("1", 1);
    await vi.advanceTimersByTimeAsync(100);
    r.request("2", 2);
    await vi.advanceTimersByTimeAsync(100);
    r.request("3", 3);
    await vi.advanceTimersByTimeAsync(199);
    expect(load).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(load).toHaveBeenCalledTimes(1);
    expect(load).toHaveBeenCalledWith(3);
    expect(done).toHaveBeenCalledWith({ ok: true, value: "frame at 3" });
  });

  it("doesn't ask again for the same frame, settings and edit", async () => {
    const { load, r } = setup();
    r.request("a", 1);
    await vi.advanceTimersByTimeAsync(200);
    r.request("a", 1);
    await vi.advanceTimersByTimeAsync(400);
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("drops an answer that arrives after a newer request", async () => {
    let finish: (v: string) => void = () => undefined;
    const load = vi.fn((at: number) => (at === 1 ? new Promise<string>((res) => (finish = res)) : Promise.resolve(`frame at ${at}`)));
    const done = vi.fn<(o: Outcome<string>) => void>();
    const r = createRefresher(200, load, done);
    r.request("1", 1);
    await vi.advanceTimersByTimeAsync(200);
    r.request("2", 2);
    finish("frame at 1");
    await vi.advanceTimersByTimeAsync(200);
    expect(done).toHaveBeenCalledTimes(1);
    expect(done).toHaveBeenCalledWith({ ok: true, value: "frame at 2" });
  });

  it("reports a failure, and asks again for the same key after cancel", async () => {
    const load = vi.fn(async () => {
      throw new Error("FFmpeg isn't installed");
    });
    const done = vi.fn<(o: Outcome<string>) => void>();
    const r = createRefresher(200, load, done);
    r.request("a", 0);
    await vi.advanceTimersByTimeAsync(200);
    expect(done.mock.calls[0]![0].ok).toBe(false);
    r.cancel();
    r.request("a", 0);
    await vi.advanceTimersByTimeAsync(200);
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("cancel drops a pending request", async () => {
    const { load, r } = setup();
    r.request("a", 1);
    r.cancel();
    await vi.advanceTimersByTimeAsync(400);
    expect(load).not.toHaveBeenCalled();
  });
});

describe("failureKind", () => {
  it("tells an engine without the command from other failures", () => {
    expect(failureKind(new Error("unknown command: scopes"))).toBe("missing");
    expect(failureKind(new Error("error: unrecognized subcommand 'scopes'"))).toBe("missing");
    expect(failureKind(new Error("FFmpeg isn't installed"))).toBe("failed");
  });
});
