// SPDX-License-Identifier: AGPL-3.0-only
// React creates the elements and hands the edit to the player engine; from
// then on the playback clock drives everything directly, without re-rendering.

import { useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useShallow } from "zustand/react/shallow";
import type { PlacedItem } from "../engine/timeline";
import { fileSrc } from "../lib/bridge";
import { playback } from "../state/playback";
import { useApp } from "../state/store";
import { CaptionOverlay } from "./CaptionOverlay";
import { GraphicsOverlay } from "./GraphicsOverlay";
import { attachLooks, showLooks } from "./clipTransforms";
import { nearItems, PlayerEngine, type PlayerModel } from "./engine";
import { attachGrades, showGrades } from "./grade";
import { fillOf, usePreviewShape } from "./shape";
import "../styles/scopes.css";

type Kind = "video" | "audio" | "image";

/** Overlays are pictures only: their sound isn't mixed, as in the export. */
function ItemElement({ item, kind, url, z, register }: { item: PlacedItem; kind: Kind; url: string | null; z: number; register: (id: string, el: HTMLMediaElement | HTMLImageElement | null) => void }) {
  if (!url) return null;
  if (kind === "image") {
    return <img ref={(el) => register(item.id, el)} className="pv-layer" style={{ zIndex: z, opacity: 0 }} src={url} alt="" draggable={false} crossOrigin="anonymous" />;
  }
  if (kind === "audio") {
    // crossOrigin: its sound goes through Web Audio (mixer.ts), which hears only what the asset protocol allows.
    return <audio ref={(el) => register(item.id, el)} src={url} preload="auto" crossOrigin="anonymous" />;
  }
  return <video ref={(el) => register(item.id, el)} className="pv-layer" style={{ zIndex: z, opacity: 0 }} src={url} preload="auto" muted playsInline crossOrigin="anonymous" />;
}

export function Player() {
  const { timeline, clips, proxies, makingProxies, mix } = useApp(
    useShallow((s) => ({ timeline: s.timeline, clips: s.status?.clips, proxies: s.proxies, makingProxies: s.makingProxies, mix: s.mix })),
  );
  const a = useRef<HTMLVideoElement>(null);
  const b = useRef<HTMLVideoElement>(null);
  const black = useRef<HTMLDivElement>(null);
  const note = useRef<HTMLSpanElement>(null);
  const items = useRef(new Map<string, HTMLMediaElement | HTMLImageElement>());
  const rooms = useRef(new Map<string, HTMLMediaElement>());
  const engine = useRef<PlayerEngine | null>(null);

  const urls = useMemo(() => {
    const map = new Map<string, string | null>();
    for (const c of clips ?? []) {
      const kind = c.kind;
      const source = kind === "video" ? (proxies[c.id] ?? c.path) : c.path;
      map.set(c.id, fileSrc(source));
    }
    return map;
  }, [clips, proxies]);
  const canPlay = useMemo(() => [...urls.values()].some(Boolean), [urls]);

  // Lowest video track first.
  const placed = useMemo(() => {
    const out: { item: PlacedItem; kind: Kind; off: boolean; z: number }[] = [];
    for (const t of timeline?.tracks ?? []) {
      if (t.main) continue;
      const n = Number(t.id.slice(1)) || 0;
      for (const item of t.items) {
        if (item.status !== "applied") continue;
        out.push({ item, kind: item.media_kind, off: t.kind === "video" ? t.hidden : t.muted, z: 10 + n });
      }
    }
    return out;
  }, [timeline]);

  const [near, setNear] = useState<Set<string>>(() => new Set());
  useEffect(() => {
    const pictures = placed.filter((p) => p.kind !== "audio").map((p) => p.item);
    let shown = "";
    const update = (t: number) => {
      const next = nearItems(pictures, t);
      const key = [...next].join(" ");
      if (key === shown) return;
      shown = key;
      if (playback.playing) flushSync(() => setNear(next));
      else setNear(next);
    };
    update(playback.time);
    return playback.subscribe(update);
  }, [placed]);
  useEffect(() => {
    if (!playback.playing) playback.announce();
  }, [near]);

  const roomTones = useMemo(() => {
    if (timeline?.audio_settings?.room_tone === false) return [];
    return Object.entries(mix?.roomTones ?? {}).flatMap(([media, file]) => {
      const url = fileSrc(file);
      return url ? [{ media, url }] : [];
    });
  }, [mix, timeline]);
  const gainDb = mix?.gainDb ?? 0;

  const model = useMemo<PlayerModel | null>(() => {
    if (!timeline) return null;
    const track = (id: string) => timeline.tracks.find((t) => t.id === id);
    return {
      timeline,
      url: (id) => urls.get(id) ?? null,
      mainHidden: track("v1")?.hidden ?? false,
      mainMuted: track("a1")?.muted ?? false,
      items: placed.map(({ item, kind, off }) => ({ item, kind, off })),
      gainDb,
    };
  }, [timeline, urls, placed, gainDb]);

  // One engine for the player's life; the clock drives it.
  useEffect(() => {
    if (!a.current || !b.current || !black.current) return;
    const e = new PlayerEngine({ main: [a.current, b.current], black: black.current, note: note.current, items: items.current, rooms: rooms.current });
    engine.current = e;
    playback.setDriver(() => e.drive(playback.time));
    const stop = playback.subscribe((t, playing, rate) => e.sync(t, playing, rate));
    return () => {
      stop();
      playback.setDriver(null);
      playback.pause();
      e.pauseAll();
      engine.current = null;
    };
  }, []);

  useEffect(() => {
    if (!model || !engine.current) return;
    engine.current.setModel(model);
    engine.current.sync(playback.time, playback.playing, playback.rate);
  }, [model]);

  useEffect(() => (a.current && b.current ? attachLooks([a.current, b.current], items.current) : undefined), []);
  // A 9:16, 1:1 or 4:5 preview fills the frame, each piece cropped as the export crops it.
  const shape = usePreviewShape();
  useEffect(() => showLooks(timeline, fillOf(shape)), [timeline, model, shape]);
  // Graded clips through their LUT (grade.ts); after the looks, so it copies the styles they write.
  const projectPath = useApp((s) => s.project?.path ?? "");
  useEffect(() => (a.current && b.current ? attachGrades([a.current, b.current], items.current) : undefined), []);
  useEffect(() => showGrades(timeline, projectPath), [timeline, projectPath, model]);

  const register = (id: string, el: HTMLMediaElement | HTMLImageElement | null) => {
    if (el) items.current.set(id, el);
    else items.current.delete(id);
  };

  const empty = !timeline || timeline.segments.length === 0;
  return (
    <div className="player">
      {/* crossOrigin: the asset protocol is another origin, and the colour stage (grade.ts) may draw these with WebGL. */}
      <video ref={a} className="pv-main" preload="auto" playsInline crossOrigin="anonymous" />
      <video ref={b} className="pv-main" preload="auto" playsInline muted crossOrigin="anonymous" />
      {placed
        .filter((p) => p.kind !== "audio" && near.has(p.item.id))
        .map((p) => (
          <ItemElement key={p.item.id} item={p.item} kind={p.kind} url={urls.get(p.item.media_id) ?? null} z={p.z} register={register} />
        ))}
      {placed
        .filter((p) => p.kind === "audio")
        .map((p) => (
          <ItemElement key={p.item.id} item={p.item} kind="audio" url={urls.get(p.item.media_id) ?? null} z={0} register={register} />
        ))}
      {roomTones.map((r) => (
        <audio
          key={r.media}
          ref={(el) => {
            if (el) rooms.current.set(r.media, el);
            else rooms.current.delete(r.media);
          }}
          src={r.url}
          preload="auto"
          loop
          crossOrigin="anonymous"
        />
      ))}
      <div ref={black} className="pv-black" aria-hidden="true" />
      <GraphicsOverlay />
      <CaptionOverlay />
      {/* The player shows this while a reversed clip plays (it steps through the frames). */}
      <span ref={note} className="pv-status pv-note" hidden>
        Reversed: the export plays it smoothly, with sound
      </span>
      {empty && <p className="frame-note">Put a video on V1 to see the edit here.</p>}
      {!empty && !canPlay && <p className="frame-note">Playback works in the desktop app.</p>}
      {makingProxies && !empty && <span className="pv-status">Making preview copies for smooth playback…</span>}
    </div>
  );
}
