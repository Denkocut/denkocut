// SPDX-License-Identifier: AGPL-3.0-only

import { useEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { inTauri } from "../lib/bridge";
import { baseName, clockShort } from "../lib/format";
import { Button, Tool } from "../ui/Button";
import { Spinner } from "../ui/bits";
import { Icon } from "../ui/Icon";
import { useTranscription } from "../engine/transcription";
import { linkProblem, splitLinks, stopStudy, studyAgain, useStudy, type StudyVideo } from "./study";

export interface Source {
  kind: "link" | "file";
  value: string;
}

export const emptyLink = (): Source => ({ kind: "link", value: "" });

const VIDEO_EXTENSIONS = ["mp4", "mov", "m4v", "mkv", "webm", "avi", "mts", "m2ts", "wmv"];

export function readySources(items: readonly Source[]): string[] {
  const ready = items.filter((s) => (s.kind === "file" ? true : s.value.trim() !== "" && linkProblem(s.value) === null)).map((s) => s.value.trim());
  return [...new Set(ready)];
}

export function sourcesProblem(items: readonly Source[]): string | false {
  if (items.some((s) => s.kind === "link" && linkProblem(s.value) !== null)) return "Fix the link marked above first";
  return readySources(items).length === 0 ? "Add a link or a file first" : false;
}

export function SourceList({ items, onChange, autoFocus = false }: { items: Source[]; onChange: (items: Source[]) => void; autoFocus?: boolean }) {
  const links = items.filter((s) => s.kind === "link");
  const files = items.filter((s) => s.kind === "file");
  const [focus, setFocus] = useState<number | null>(autoFocus ? 0 : null);
  const [touched, setTouched] = useState<Set<number>>(new Set());
  const refs = useRef<(HTMLInputElement | null)[]>([]);

  useEffect(() => {
    if (focus === null) return;
    refs.current[focus]?.focus();
    setFocus(null);
  }, [focus]);

  // Links keep their order, then the files; with no link left, one empty field stays.
  const update = (nextLinks: Source[], nextFiles: Source[] = files) => onChange([...(nextLinks.length > 0 ? nextLinks : [emptyLink()]), ...nextFiles]);
  const replace = (i: number, rows: Source[]) => update([...links.slice(0, i), ...rows, ...links.slice(i + 1)]);
  const removeLink = (i: number) => {
    update(links.filter((_, k) => k !== i));
    setFocus(Math.max(0, Math.min(i, links.length - 2)));
  };
  const addRow = () => {
    update([...links, emptyLink()]);
    setFocus(links.length);
  };
  const onPaste = (i: number) => (event: ClipboardEvent<HTMLInputElement>) => {
    const pasted = splitLinks(event.clipboardData.getData("text"));
    if (pasted.length < 2) return;
    event.preventDefault();
    replace(i, pasted.map((value) => ({ kind: "link" as const, value })));
    setFocus(i + pasted.length - 1);
  };
  const onKey = (i: number) => (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    if (i === links.length - 1) addRow();
    else setFocus(i + 1);
  };
  const chooseFiles = async () => {
    const chosen = await open({ multiple: true, directory: false, title: "Choose your videos", filters: [{ name: "Videos", extensions: VIDEO_EXTENSIONS }] });
    const added = (chosen ?? []).filter((value) => !files.some((f) => f.value === value)).map((value) => ({ kind: "file" as const, value }));
    if (added.length > 0) update(links, [...files, ...added]);
  };

  return (
    <div className="ts-sources">
      <section className="ts-option" aria-labelledby="ts-links-h">
        <p id="ts-links-h" className="ts-option-title">
          YouTube links
        </p>
        <ul className="ts-rows">
          {links.map((item, i) => {
            const problem = touched.has(i) ? linkProblem(item.value) : null;
            return (
              <li key={`l-${i}`} className="ts-row">
                <div className="ts-link">
                  <input
                    ref={(el) => {
                      refs.current[i] = el;
                    }}
                    className="field-input"
                    type="url"
                    inputMode="url"
                    autoComplete="off"
                    spellCheck={false}
                    aria-label={`YouTube link ${i + 1}`}
                    aria-invalid={problem ? true : undefined}
                    placeholder="https://www.youtube.com/watch?v=…"
                    value={item.value}
                    onChange={(e) => replace(i, [{ kind: "link", value: e.target.value }])}
                    onBlur={() => setTouched((t) => new Set(t).add(i))}
                    onPaste={onPaste(i)}
                    onKeyDown={onKey(i)}
                  />
                  {links.length > 1 && <Tool label={`Remove link ${i + 1}`} icon="close" onClick={() => removeLink(i)} />}
                </div>
                {problem && <span className="field-error">{problem}</span>}
              </li>
            );
          })}
        </ul>
        <div className="ts-source-actions">
          <Button variant="ghost" icon="plus" onClick={addRow}>
            Add another link
          </Button>
        </div>
      </section>

      <section className="ts-option" aria-labelledby="ts-files-h">
        <p id="ts-files-h" className="ts-option-title">
          Or your video files
        </p>
        {files.length > 0 && (
          <ul className="ts-rows">
            {files.map((item) => (
              <li key={item.value} className="ts-row ts-file">
                <Icon name="file" size={14} />
                <span className="ts-file-name" title={item.value}>
                  <bdi>{baseName(item.value)}</bdi>
                </span>
                <Tool
                  label={`Remove ${baseName(item.value)}`}
                  icon="close"
                  onClick={() =>
                    update(
                      links,
                      files.filter((f) => f.value !== item.value),
                    )
                  }
                />
              </li>
            ))}
          </ul>
        )}
        <div className="ts-files-line">
          <Button icon="folder" disabled={inTauri ? false : "Choose files in the desktop app"} onClick={() => void chooseFiles()}>
            Choose files
          </Button>
          <span className="field-hint">They stay on this computer. Nothing is uploaded.</span>
        </div>
      </section>
    </div>
  );
}

/** Something the study downloads first, with how far it's got (in MB; total 0 until it's known). */
function DownloadRow({ name, done, total, why }: { name: string; done: number; total: number; why: string }) {
  return (
    <div className="ts-video is-adding">
      <span className="ts-video-ic" aria-hidden="true">
        <Spinner small />
      </span>
      <span className="ts-video-text">
        <span className="ts-video-name">{name}</span>
        <span className="ts-video-step" role="status">
          {total > 0 ? `Downloading, ${done} of ${total} MB. ` : "Getting ready to download. "}
          {why}
        </span>
      </span>
      <span className="settings-meter ts-meter" aria-hidden="true">
        <span style={{ transform: `scaleX(${total > 0 ? Math.min(1, done / total) : 0})` }} />
      </span>
    </div>
  );
}

function stepText(video: StudyVideo): string {
  const step = video.step;
  switch (step.kind) {
    case "waiting":
      return "Waiting";
    case "adding":
      return /^https?:/i.test(video.source) ? (step.percent === null ? "Starting the download" : `Downloading, ${step.percent}%`) : "Adding";
    case "measuring":
      return step.doing;
    case "done":
      return "Studied";
    case "failed":
      return step.reason;
  }
}

function useElapsed(from: number | null): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (from === null) return;
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [from]);
  return from === null ? 0 : Math.max(0, (now - from) / 1000);
}

export function LeftOutVideos() {
  const videos = useStudy((s) => s.videos);
  const failed = videos.filter((v) => v.step.kind === "failed");
  if (failed.length === 0) return null;
  return (
    <ul className="ts-videos" aria-label="Videos left out">
      {failed.map((v) => (
        <li key={v.source} className="ts-video is-failed">
          <span className="ts-video-ic" aria-hidden="true">
            <Icon name="close" size={14} />
          </span>
          <span className="ts-video-text">
            <span className="ts-video-name" title={v.source}>
              <bdi>{/^https?:/i.test(v.source) ? v.source : baseName(v.source)}</bdi>
            </span>
            <span className="ts-video-step">Left out: {stepText(v)}</span>
          </span>
        </li>
      ))}
    </ul>
  );
}

export function StudyProgress() {
  const { videos, phase, writingSince, doing, writer, problem } = useStudy();
  const elapsed = useElapsed(phase === "writing" ? writingSince : null);
  const running = phase === "videos" || phase === "writing";
  const downloading = useTranscription((s) => s.downloading);
  const engines = useTranscription((s) => s.settings?.engines);
  const linkTools = useStudy((s) => s.linkTools);
  const model = downloading && engines?.find((e) => e.id === downloading.engine)?.name;

  return (
    <div className="ts-progress">
      {phase === "videos" && downloading && (
        <DownloadRow name={`Speech model: ${model ?? downloading.engine}`} done={Math.floor(downloading.done / 1e6)} total={Math.ceil(downloading.total / 1e6)} why="It transcribes your videos on this computer." />
      )}
      {phase === "videos" && linkTools && <DownloadRow name="yt-dlp and Deno" done={linkTools.done} total={linkTools.total} why="They download your YouTube videos." />}
      <ul className="ts-videos" aria-label="Your videos">
        {videos.map((v) => (
          <li key={v.source} className={`ts-video is-${v.step.kind}`}>
            <span className="ts-video-ic" aria-hidden="true">
              {v.step.kind === "done" ? (
                <Icon name="check" size={14} />
              ) : v.step.kind === "failed" ? (
                <Icon name="close" size={14} />
              ) : v.step.kind === "waiting" ? (
                <span className="ts-dot" />
              ) : (
                <Spinner small />
              )}
            </span>
            <span className="ts-video-text">
              <span className="ts-video-name" title={v.source}>
                <bdi>{v.title ?? (/^https?:/i.test(v.source) ? v.source : baseName(v.source))}</bdi>
              </span>
              <span className="ts-video-step" role={v.step.kind === "failed" ? "alert" : undefined}>
                {stepText(v)}
              </span>
            </span>
            {v.step.kind === "adding" && v.step.percent !== null && (
              <span className="settings-meter ts-meter" aria-hidden="true">
                <span style={{ transform: `scaleX(${v.step.percent / 100})` }} />
              </span>
            )}
          </li>
        ))}
      </ul>

      <div className="ts-writing" role="status">
        {phase === "videos" && (
          <>
            <span className="ts-writing-text">Studying on this computer. You can keep going; it carries on.</span>
            <Button variant="ghost" onClick={stopStudy}>
              Stop
            </Button>
          </>
        )}
        {phase === "writing" && (
          <>
            <Spinner small />
            <span className="ts-writing-text">
              {writer ?? "Your agent"} is writing your preferences{doing ? `: ${doing.toLowerCase()}` : ""}
              <span className="ts-elapsed"> {clockShort(elapsed)}</span>
            </span>
            <Button variant="ghost" onClick={stopStudy}>
              Stop
            </Button>
          </>
        )}
        {phase === "stopped" && (
          <>
            <span className="ts-writing-text">Stopped. The videos studied so far are kept.</span>
            <Button onClick={studyAgain}>Carry on</Button>
          </>
        )}
      </div>
      {phase === "failed" && problem && (
        <div className="ts-problem" role="alert">
          <span>{problem}</span>
          {!running && <Button onClick={studyAgain}>Try again</Button>}
        </div>
      )}
    </div>
  );
}
