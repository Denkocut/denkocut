// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useState, type FormEvent } from "react";
import { onProgress } from "../../engine";
import { findShots, type FoundShot } from "../../engine/find";
import { fileSrc } from "../../lib/bridge";
import { baseName, clockShort } from "../../lib/format";
import { placeMedia } from "../../state/edits";
import { playheadNow } from "../../state/playback";
import { errorText } from "../../state/tasks";
import { useApp } from "../../state/store";
import { Spinner } from "../../ui/bits";

type Search = { state: "idle" } | { state: "searching" } | { state: "done"; query: string; shots: FoundShot[] } | { state: "failed"; text: string };

/** The one just above V1, as Media's own "Place at the playhead". */
function pictureTrack(): string {
  const tl = useApp.getState().timeline;
  return tl?.tracks.filter((t) => !t.main && t.accepts.includes("video")).at(-1)?.id ?? "new";
}

export function FindShots() {
  const project = useApp((s) => s.project?.path);
  const [search, setSearch] = useState<Search>({ state: "idle" });
  const [download, setDownload] = useState<string | null>(null);

  useEffect(() => {
    if (search.state !== "searching") return;
    let stop: (() => void) | null = null;
    let live = true;
    void onProgress((line) => {
      if (line.startsWith("Downloading")) setDownload(line);
    }).then((off) => (live ? (stop = off) : off()));
    return () => {
      live = false;
      stop?.();
      setDownload(null);
    };
  }, [search.state]);

  const submit = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const q = new FormData(e.currentTarget).get("q");
    const text = typeof q === "string" ? q.trim() : "";
    if (!project || !text) return;
    setSearch({ state: "searching" });
    findShots(project, text).then(
      (shots) => setSearch({ state: "done", query: text, shots }),
      (err: unknown) => setSearch({ state: "failed", text: errorText(err) }),
    );
  };

  const place = (s: FoundShot) => void placeMedia(s.media, pictureTrack(), playheadNow(), { from: s.from, length: Math.max(0.5, s.to - s.from) });

  return (
    <section aria-labelledby="media-find" className="mfind">
      <h3 id="media-find" className="group-label">
        Find a shot
      </h3>
      <form role="search" onSubmit={submit}>
        <input name="q" type="search" className="field-input" placeholder="a hand pouring coffee" aria-labelledby="media-find" enterKeyHint="search" autoComplete="off" />
      </form>
      <div role="status" className="mfind-status">
        {search.state === "searching" && (
          <span className="mfind-note">
            <Spinner /> {download ?? "Looking through your footage…"}
          </span>
        )}
        {search.state === "failed" && <span className="mfind-note warn">{search.text}</span>}
        {search.state === "done" && search.shots.length === 0 && <span className="mfind-note">No shots look like that.</span>}
      </div>
      {search.state === "done" && search.shots.length > 0 && (
        <ul className="media-list" aria-label={`Shots like “${search.query}”`}>
          {search.shots.map((s) => {
            const name = baseName(s.file);
            const span = `${clockShort(s.from)}–${clockShort(s.to)}`;
            return (
              <li key={`${s.media}-${s.from}`}>
                <button type="button" className={s.in_edit ? "media used" : "media"} aria-label={`${name}, ${span}${s.in_edit ? ", in the edit" : ""}. Place at the playhead`} onClick={() => place(s)}>
                  <span className="thumb video" aria-hidden="true">
                    <img src={fileSrc(s.still) ?? undefined} alt="" draggable={false} />
                  </span>
                  <span className="mtext">
                    <span className="name">{name}</span>
                    <span className="m">{span}</span>
                  </span>
                  {s.in_edit && <span className="status">In the edit</span>}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
