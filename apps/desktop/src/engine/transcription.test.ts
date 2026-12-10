import { beforeEach, describe, expect, it, vi } from "vitest";

const engine = vi.hoisted(() => ({
  run: vi.fn(),
  runInBackground: vi.fn(),
  onBackgroundProgress: vi.fn(),
}));
vi.mock("../engine", () => engine);
vi.mock("../lib/bridge", () => ({ call: vi.fn() }));
vi.mock("../state/tasks", () => ({ errorText: (e: unknown) => (e instanceof Error ? e.message : String(e)) }));

import { ensureSpeechModel, useTranscription } from "./transcription";

function settings(chosen: "whisper" | "deepgram", found: boolean) {
  return {
    engine: chosen,
    chosen: true,
    terms: [],
    engines: [
      { id: "whisper", name: "Whisper", cloud: false, ready: found, why: null, model: { bytes: 574_041_195, found, removable: true } },
      { id: "deepgram", name: "Deepgram", cloud: true, ready: true, why: null, model: null },
    ],
  };
}

beforeEach(() => {
  vi.resetAllMocks();
  engine.onBackgroundProgress.mockResolvedValue(() => undefined);
  useTranscription.setState({ settings: null, downloading: null, failed: null });
});

describe("ensureSpeechModel", () => {
  it("downloads the chosen engine's missing model, then lets transcribing go ahead", async () => {
    engine.run.mockResolvedValue(settings("whisper", false));
    engine.runInBackground.mockResolvedValue(settings("whisper", true));
    expect(await ensureSpeechModel()).toBeNull();
    expect(engine.runInBackground).toHaveBeenCalledExactlyOnceWith("transcription", { download: "whisper" });
  });

  it("downloads once when two callers ask at the same time, and both wait for it", async () => {
    engine.run.mockResolvedValue(settings("whisper", false));
    let finish: (value: unknown) => void = () => undefined;
    engine.runInBackground.mockReturnValue(new Promise((resolve) => (finish = resolve)));
    let settledCount = 0;
    const both = Promise.all([ensureSpeechModel(), ensureSpeechModel()].map((p) => p.then((r) => (settledCount++, r))));
    await vi.waitFor(() => expect(engine.runInBackground).toHaveBeenCalled());
    expect(settledCount).toBe(0);
    finish(settings("whisper", true));
    expect(await both).toEqual([null, null]);
    expect(engine.runInBackground).toHaveBeenCalledTimes(1);
  });

  it("downloads nothing for a cloud service", async () => {
    engine.run.mockResolvedValue(settings("deepgram", false));
    expect(await ensureSpeechModel()).toBeNull();
    expect(engine.runInBackground).not.toHaveBeenCalled();
  });

  it("says why when the download fails", async () => {
    engine.run.mockResolvedValue(settings("whisper", false));
    engine.runInBackground.mockRejectedValue(new Error("No internet connection."));
    expect(await ensureSpeechModel()).toBe("Couldn't download Whisper: No internet connection.");
  });
});
