// SPDX-License-Identifier: AGPL-3.0-only
// Voices has a row per clip that speaks (a recording, since its mic and
// room are the same in every piece of it).

import { useEffect, useMemo, type ReactNode } from "react";
import { useShallow } from "zustand/react/shallow";
import { hoverMedia } from "../../state/marks";
import { movePlayhead, playheadNow } from "../../state/playback";
import { useApp } from "../../state/store";
import type { TimelineV2 } from "../../engine/timeline";
import { EmptyState, PanelHeader, Spinner } from "../../ui/bits";
import { Segmented, Slider, SwitchRow, type Option } from "../../ui/controls";
import { Icon } from "../../ui/Icon";
import { dragLevel, measure, setChannel, setClean, setCrossfade, setEven, setLevel, setRoomTone, setTone, toggleRow, useAudio, type Place } from "./actions";
import { decibels, details, flagText, nextPlace, placedSounds, placesOf, spread, summary, twoMics, voices, whereText, type Clean, type Even, type Tone, type Voice } from "./model";
import "../../styles/audio.css";

const CLEANS: readonly Option<Clean>[] = [
  { value: "off", label: "Off" },
  { value: "light", label: "Light" },
  { value: "strong", label: "Strong" },
];
const TONES: readonly Option<Tone>[] = [
  { value: "off", label: "Off" },
  { value: "auto", label: "Auto" },
];
const EVENS: readonly Option<Even>[] = [
  { value: "off", label: "Off" },
  { value: "light", label: "Light" },
  { value: "medium", label: "Medium" },
];
const CHANNELS: readonly Option<"both" | "left" | "right">[] = [
  { value: "both", label: "Both" },
  { value: "left", label: "Left" },
  { value: "right", label: "Right" },
];

function PlaceError({ place }: { place: Place }) {
  const error = useAudio((s) => (s.error?.place === place ? s.error.text : null));
  return error ? (
    <p className="au-error" role="alert">
      {error}
    </p>
  ) : null;
}

function Section({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="au-sec" aria-labelledby={id}>
      <h3 id={id} className="au-h">
        {title}
      </h3>
      {children}
    </section>
  );
}

/** Nothing until the mix is first measured. */
function MixFlags() {
  const { mix, measuring } = useApp(useShallow((s) => ({ mix: s.mix, measuring: s.measuringMix })));
  if (!mix) {
    return measuring ? (
      <p className="au-hint au-checking">
        <Spinner small />
        Checking the mix
      </p>
    ) : null;
  }
  if (mix.flags.length === 0) return <p className="au-hint">Nothing in the mix stands out.</p>;
  return (
    <>
      <p className="au-l au-flags-l" id="au-flags-l">
        Listen to
      </p>
      <ul className="au-items" aria-labelledby="au-flags-l">
        {mix.flags.map((f) => {
          const { title, meta } = flagText(f);
          return (
            <li key={`${f.kind}-${f.from}`}>
              <button type="button" className="au-item au-flag" onClick={() => movePlayhead(f.from)}>
                <span className="au-item-text">
                  <span className="au-item-name">{title}</span>
                  <span className="au-item-meta">{meta}</span>
                </span>
                <Icon name="nextChange" className="au-item-go" />
                <span className="sr-only">, go there</span>
              </button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

function VoiceRow({ voice, timeline }: { voice: Voice; timeline: TimelineV2 }) {
  const { open, sound, measuring, draft } = useAudio(
    useShallow((s) => ({
      open: s.open[voice.media] === true,
      sound: s.sounds.get(voice.media),
      measuring: s.measuring.has(voice.media) || (s.measuring.has("*") && !s.sounds.has(voice.media)),
      draft: s.draft[voice.media],
    })),
  );
  const bodyId = `au-v-${voice.media}`;
  const line = measuring ? null : summary(sound);
  const level = draft ?? voice.level;
  const mics = twoMics(sound) || voice.channel !== null;
  const places = useMemo(() => placesOf(timeline, voice.media), [timeline, voice.media]);
  const where = whereText(places);
  const goNext = () => {
    const next = nextPlace(places, playheadNow());
    if (!next) return;
    movePlayhead(next.start);
    useApp.setState({ selected: next.select });
  };
  return (
    <div
      className="au-voice"
      onPointerEnter={() => hoverMedia(voice.media)}
      onPointerLeave={() => hoverMedia(null)}
      onFocus={() => hoverMedia(voice.media)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) hoverMedia(null);
      }}
    >
      <button type="button" className="au-voice-head" aria-expanded={open} aria-controls={bodyId} onClick={() => toggleRow(voice.media)}>
        <Icon name="chevronRight" className={open ? "chev open" : "chev"} />
        <span className="au-voice-name" title={voice.file}>
          {voice.file}
        </span>
        <span className="au-voice-sum">
          {measuring ? (
            <>
              <Spinner small />
              Measuring
            </>
          ) : (
            line
          )}
        </span>
      </button>
      {where && (
        <button type="button" className="au-where" aria-label={`${where}, go to its next piece`} onClick={goNext}>
          {where}
          <Icon name="nextChange" className="au-where-go" />
        </button>
      )}
      <div className="au-field">
        <span className="au-l" aria-hidden="true">
          Clean
        </span>
        <Segmented className="au-seg" label={`Clean up ${voice.file}`} options={CLEANS} value={voice.clean} onChange={(c) => c !== voice.clean && void setClean(voice, c)} />
      </div>
      {open && (
        <div className="au-voice-more" id={bodyId}>
          <div className="au-field">
            <span className="au-l" aria-hidden="true">
              Tone
            </span>
            <Segmented className="au-seg" label={`Tone of ${voice.file}`} options={TONES} value={voice.tone} onChange={(t) => t !== voice.tone && void setTone(voice.media, t)} />
          </div>
          <div className="au-field">
            <span className="au-l" aria-hidden="true">
              Even out
            </span>
            <Segmented className="au-seg" label={`Even out ${voice.file}`} options={EVENS} value={voice.even} onChange={(e) => e !== voice.even && void setEven(voice.media, e)} />
          </div>
          <Slider
            className="au-slider"
            label="Level"
            value={level}
            min={-12}
            max={12}
            step={0.5}
            defaultValue={0}
            format={decibels}
            onChange={(v) => dragLevel(voice.media, v)}
            onCommit={(v) => (v === voice.level ? dragLevel(voice.media, v) : void setLevel(voice.media, v))}
          />
          {mics && (
            <div className="au-field">
              <span className="au-l" aria-hidden="true">
                Mic
              </span>
              <Segmented className="au-seg" label={`Which channel of ${voice.file} plays`} options={CHANNELS} value={voice.channel ?? "both"} onChange={(c) => void setChannel(voice.media, c)} />
              {voice.channel === null && <p className="au-hint">Left and right sound like two different mics. Try each and keep the clearer one.</p>}
            </div>
          )}
          {sound && (
            <dl className="au-facts">
              {details(sound).map((d) => (
                <div key={d.label} className={d.warn ? "au-fact warn" : "au-fact"}>
                  <dt>{d.label}</dt>
                  <dd>{d.value}</dd>
                </div>
              ))}
            </dl>
          )}
        </div>
      )}
      <PlaceError place={`voice:${voice.media}`} />
    </div>
  );
}

export function AudioPanel() {
  const { timeline, status, project } = useApp(useShallow((s) => ({ timeline: s.timeline, status: s.status, project: s.project })));
  const { sounds, missing } = useAudio(useShallow((s) => ({ sounds: s.sounds, missing: s.missing })));
  const list = useMemo(() => (status ? voices(status.clips, status.edit.clip_order) : []), [status]);
  const placed = useMemo(() => (timeline ? placedSounds(timeline) : []), [timeline]);

  // The engine keeps what it measured, so this is cheap on every open.
  const path = project?.path ?? null;
  const speaking = list.map((v) => v.media).join("|");
  useEffect(() => {
    if (path && speaking) void measure();
  }, [path, speaking]);
  // A lit clip never outlives the panel.
  useEffect(() => () => hoverMedia(null), []);

  const header = <PanelHeader id="side-panel-title" title="Audio" />;
  if (!timeline || !status) {
    return (
      <>
        {header}
        <div className="panel-body scroll">
          <EmptyState title="No project open" text="Open a folder of clips to set how the video sounds." />
        </div>
      </>
    );
  }
  const apart = spread(list, sounds);
  const crossfade = (timeline.audio_settings?.crossfade_frames ?? 0) > 0;
  const roomTone = timeline.audio_settings?.room_tone;
  const old = missing.includes("sound");
  return (
    <>
      {header}
      <div className="panel-body scroll au-body">
        <Section id="au-loud-h" title="Loudness">
          <dl className="au-facts au-target">
            <div className="au-fact">
              <dt>Exports play at</dt>
              <dd>−14 LUFS</dd>
            </div>
          </dl>
          <p className="au-hint">−16 LUFS for sound on its own.</p>
          {apart !== null && apart > 1 && (
            <p className="au-note">
              The voices are {apart.toFixed(1)} dB apart. Open each one and set its level so they match.
            </p>
          )}
          {old && <p className="au-note">Needs a newer engine to measure the voices. Update DenkoCut.</p>}
          <MixFlags />
          <PlaceError place="loudness" />
        </Section>

        <Section id="au-voices-h" title="Voices">
          {list.length > 0 ? (
            list.map((v) => <VoiceRow key={v.media} voice={v} timeline={timeline} />)
          ) : (
            <p className="au-note">Clips that speak show here once they're transcribed.</p>
          )}
        </Section>

        <Section id="au-joins-h" title="Joins">
          <SwitchRow label="Crossfade the sound at every cut" sub="2 frames. Stops clicks where the transcript was cut" checked={crossfade} onChange={(on) => void setCrossfade(on)} />
          {roomTone !== undefined && roomTone !== null && (
            <SwitchRow
              label="Fill gaps with room tone"
              sub="Under gaps, freeze frames and muted stretches, from each clip's own pauses"
              checked={roomTone}
              onChange={(on) => void setRoomTone(on)}
            />
          )}
          <PlaceError place="joins" />
        </Section>

        <Section id="au-music-h" title="Music and effects">
          {placed.length > 0 ? (
            <ul className="au-items">
              {placed.map((p) => (
                <li key={p.id}>
                  <button
                    type="button"
                    className="au-item"
                    onClick={() => {
                      useApp.setState({ selected: { kind: "placed", id: p.id } });
                      useApp.getState().setView({ tab: "inspector" });
                    }}
                  >
                    <Icon name="trackAudio" className="au-item-icon" />
                    <span className="au-item-text">
                      <span className="au-item-name">{p.file}</span>
                      <span className="au-item-meta">
                        {p.track} · {decibels(p.gain)}
                        {p.dips ? " · Dips under speech" : ""}
                      </span>
                    </span>
                    <Icon name="chevronRight" className="au-item-go" />
                    <span className="sr-only">, open in the Inspector</span>
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="au-note">Drag music or a sound from Media onto a sound track.</p>
          )}
        </Section>
      </div>
    </>
  );
}
