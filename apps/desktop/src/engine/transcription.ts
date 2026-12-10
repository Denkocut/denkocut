// A cloud service is only ever used when the person chose it here.

import { z } from "zod";
import { create } from "zustand";
import { onBackgroundProgress, run, runInBackground } from "../engine";
import { call } from "../lib/bridge";
import { errorText } from "../state/tasks";

export const SPEECH_ENGINES = ["whisper", "parakeet-v2", "parakeet-v3", "deepgram", "assemblyai", "elevenlabs", "denkocut"] as const;
export type SpeechEngine = (typeof SPEECH_ENGINES)[number];
export type SpeechService = Extract<SpeechEngine, "deepgram" | "assemblyai" | "elevenlabs">;

export const TranscriptionSchema = z.object({
  engine: z.enum(SPEECH_ENGINES),
  /** Whether the person chose it (otherwise Whisper). */
  chosen: z.boolean(),
  terms: z.array(z.string()),
  engines: z.array(
    z.object({
      id: z.enum(SPEECH_ENGINES),
      name: z.string(),
      cloud: z.boolean(),
      ready: z.boolean(),
      why: z.string().nullish(),
      /** An engine on this computer's model; null for a service. */
      model: z.object({ bytes: z.number(), found: z.boolean(), removable: z.boolean() }).nullable(),
    }),
  ),
});
export type Transcription = z.infer<typeof TranscriptionSchema>;

export function isService(engine: SpeechEngine): engine is SpeechService {
  return engine === "deepgram" || engine === "assemblyai" || engine === "elevenlabs";
}

/**
 * Kept here rather than in the Settings dialog so a download carries on, and
 * shows again, after the dialog closes. One download runs at a time.
 */
export const useTranscription = create<{
  settings: Transcription | null;
  downloading: { engine: SpeechEngine; done: number; total: number; stopping: boolean } | null;
  /** Also set when the person stopped it (`stopped`: how far it got). */
  failed: { engine: SpeechEngine; error: string; stopped: string | null } | null;
}>(() => ({ settings: null, downloading: null, failed: null }));

async function settled(result: Promise<unknown>): Promise<Transcription> {
  const settings = TranscriptionSchema.parse(await result);
  useTranscription.setState({ settings });
  return settings;
}

export function getTranscription(): Promise<Transcription> {
  return settled(run("transcription", {}));
}

/** `terms` is a comma-separated list. */
export function setTranscription(change: { engine?: SpeechEngine; terms?: string }): Promise<Transcription> {
  return settled(run("transcription", change));
}

/** Beside the task queue, so editing goes on. */
export async function downloadModel(engine: SpeechEngine, total: number): Promise<void> {
  if (useTranscription.getState().downloading) return;
  useTranscription.setState({ downloading: { engine, done: 0, total, stopping: false }, failed: null });
  const stop = await onBackgroundProgress((line) => {
    const mb = /: (\d+) of (\d+) MB$/.exec(line);
    if (!line.startsWith("Downloading ") || !mb) return;
    useTranscription.setState((s) => (s.downloading ? { downloading: { ...s.downloading, done: Number(mb[1]) * 1e6 } } : s));
  });
  try {
    await settled(runInBackground("transcription", { download: engine }));
  } catch (e) {
    const d = useTranscription.getState().downloading;
    const stopped = d?.stopping ? `${Math.floor(d.done / 1e6)} of ${Math.ceil(d.total / 1e6)} MB` : null;
    useTranscription.setState({ failed: { engine, error: errorText(e), stopped } });
  } finally {
    stop();
    useTranscription.setState({ downloading: null });
  }
}

function downloadsDone(): Promise<void> {
  if (!useTranscription.getState().downloading) return Promise.resolve();
  return new Promise((resolve) => {
    const stop = useTranscription.subscribe((s) => {
      if (s.downloading) return;
      stop();
      resolve();
    });
  });
}

/** Null when transcribing can go ahead; otherwise why the model still isn't here. */
export async function ensureSpeechModel(): Promise<string | null> {
  await downloadsDone();
  const settings = await getTranscription().catch(() => null);
  const engine = settings?.engines.find((e) => e.id === settings.engine);
  if (!engine?.model || engine.model.found) return null;
  await downloadModel(engine.id, engine.model.bytes);
  // downloadModel returns at once when another caller's download is running.
  await downloadsDone();
  const failed = useTranscription.getState().failed;
  if (failed?.engine !== engine.id) return null;
  return failed.stopped ? `The ${engine.name} download was stopped at ${failed.stopped}. Try again to carry on.` : `Couldn't download ${engine.name}: ${failed.error}`;
}

/** What's downloaded stays, and the next download carries on. */
export async function stopDownload(): Promise<void> {
  useTranscription.setState((s) => (s.downloading ? { downloading: { ...s.downloading, stopping: true } } : s));
  await call("speech_download_stop");
}

export function removeModel(engine: SpeechEngine): Promise<Transcription> {
  return settled(run("transcription", { remove: engine }));
}
