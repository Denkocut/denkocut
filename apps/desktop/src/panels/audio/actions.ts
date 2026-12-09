// SPDX-License-Identifier: AGPL-3.0-only
// `sound` runs beside the task queue so a long first measure never holds up
// editing.

import { create } from "zustand";
import { run, runInBackground, type Author } from "../../engine";
import { errorText, refresh, task } from "../../state/tasks";
import { useApp } from "../../state/store";
import { SoundReportSchema, type ClipSound, type Clean, type Even, type Tone, type Voice } from "./model";

export type Place = "loudness" | "joins" | `voice:${string}`;

interface AudioState {
  open: Record<string, boolean>;
  /** By clip, for the project in `soundsFor`. */
  sounds: Map<string, ClipSound>;
  soundsFor: string | null;
  measuring: Set<string>;
  draft: Record<string, number>;
  /** Commands this engine doesn't have (an older engine than the app). */
  missing: string[];
  error: { place: Place; text: string } | null;
}

export const useAudio = create<AudioState>(() => ({
  open: {},
  sounds: new Map(),
  soundsFor: null,
  measuring: new Set(),
  draft: {},
  missing: [],
  error: null,
}));

const AUTHOR: Author = "human";

const MISSING = /unknown command|unrecognized subcommand|isn't available in the browser view/i;

function failed(name: string, place: Place, e: unknown) {
  const text = errorText(e);
  if (MISSING.test(text)) useAudio.setState((s) => ({ missing: s.missing.includes(name) ? s.missing : [...s.missing, name] }));
  else useAudio.setState({ error: { place, text } });
}

async function act(label: string, place: Place, name: string, input: Record<string, unknown>): Promise<boolean> {
  const project = useApp.getState().project;
  if (!project) return false;
  useAudio.setState({ error: null });
  try {
    await task(
      label,
      async () => {
        await run(name, { project: project.path, ...input, apply: true }, AUTHOR);
        await refresh();
      },
      { rethrow: true },
    );
    return true;
  } catch (e) {
    failed(name, place, e);
    return false;
  }
}

/** All clips when `media` is left out. */
export async function measure(media?: string): Promise<void> {
  const project = useApp.getState().project;
  if (!project) return;
  const s = useAudio.getState();
  const fresh = s.soundsFor !== project.path;
  const ids = media ? [media] : ["*"];
  useAudio.setState({
    soundsFor: project.path,
    sounds: fresh ? new Map() : s.sounds,
    measuring: new Set([...(fresh ? [] : s.measuring), ...ids]),
  });
  try {
    const report = SoundReportSchema.parse(await runInBackground("sound", { project: project.path, media }));
    if (useAudio.getState().soundsFor !== project.path) return;
    useAudio.setState((now) => {
      const sounds = new Map(now.sounds);
      for (const c of report.clips) sounds.set(c.media, c);
      return { sounds };
    });
  } catch (e) {
    failed("sound", "loudness", e);
  } finally {
    useAudio.setState((now) => {
      const measuring = new Set(now.measuring);
      for (const id of ids) measuring.delete(id);
      return { measuring };
    });
  }
}

export function toggleRow(media: string): void {
  useAudio.setState((s) => ({ open: { ...s.open, [media]: !s.open[media] } }));
}

export async function setClean(voice: Voice, clean: Clean): Promise<void> {
  const input = clean === "off" ? { media: voice.media, clean: "off" } : { media: voice.media, clean: voice.mode, strength: clean };
  const label = clean === "off" ? "Putting the sound back" : "Cleaning up the voice";
  if (await act(label, `voice:${voice.media}`, "voice", input)) void measure(voice.media);
}

export async function setTone(media: string, tone: Tone): Promise<void> {
  if (await act(tone === "off" ? "Taking the tone off" : "Setting the tone", `voice:${media}`, "voice", { media, tone })) void measure(media);
}

export async function setEven(media: string, even: Even): Promise<void> {
  if (await act(even === "off" ? "Taking even out off" : "Evening out the voice", `voice:${media}`, "voice", { media, even })) void measure(media);
}

export function dragLevel(media: string, db: number): void {
  useAudio.setState((s) => ({ draft: { ...s.draft, [media]: db } }));
}

export async function setLevel(media: string, db: number): Promise<void> {
  await act("Changing the voice's level", `voice:${media}`, "gain", { media, db });
  useAudio.setState((s) => {
    const draft = { ...s.draft };
    delete draft[media];
    return { draft };
  });
}

/** Play one mic of a two-mic clip on both speakers. */
export function setChannel(media: string, channel: "left" | "right" | "both"): Promise<boolean> {
  return act(channel === "both" ? "Playing both channels" : `Playing the ${channel} channel`, `voice:${media}`, "gain", { media, channel });
}

export function setCrossfade(on: boolean): Promise<boolean> {
  return act("Changing crossfades", "joins", "audio", on ? { crossfade_frames: 2 } : { no_crossfade: true });
}

export function setRoomTone(on: boolean): Promise<boolean> {
  return act(on ? "Filling gaps with room tone" : "Leaving gaps silent", "joins", "audio", { room_tone: on ? "on" : "off" });
}
