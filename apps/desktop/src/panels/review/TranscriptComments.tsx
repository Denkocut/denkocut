// SPDX-License-Identifier: AGPL-3.0-only
// The underline is a neutral ink so it never reads as the amber highlighter,
// which is for changes. A double-click opens the comment, because a single
// click still selects words.
//
// Like the highlighter, it's one <style> element of word ids, plus the
// tooltip written onto those words, so no word re-renders for a comment and
// a two-hour transcript stays fast.

import { useEffect, useLayoutEffect, useMemo } from "react";
import { clip as shorten } from "../../lib/format";
import type { TranscriptDoc } from "../transcript/model";
import { selectComment, useReview, useReviewSync } from "./cloudReview";

const EPS = 0.001;

interface Mark {
  comment: string;
  tip: string;
  words: string[];
}

export function CommentMarks({ doc }: { doc: TranscriptDoc }) {
  const { comments: on } = useReviewSync();
  const comments = useReview((s) => s.comments);

  const marks = useMemo(() => {
    const out: Mark[] = [];
    if (!on) return out;
    for (const c of comments) {
      const w = c.anchor.words;
      // A comment made at the playhead points at a moment, not at words.
      if (c.resolved || !w || w.end - w.start <= EPS) continue;
      const clip = doc.clips.find((x) => x.media === w.media_id);
      const words = (clip?.words ?? []).filter((x) => (x.start + x.end) / 2 >= w.start - EPS && (x.start + x.end) / 2 <= w.end + EPS).map((x) => x.id);
      if (words.length === 0) continue;
      out.push({ comment: c.id, tip: `${c.author.name.trim() || "Someone"}: ${shorten(c.text, 140)} Double-click to open it.`, words });
    }
    return out;
  }, [on, comments, doc]);

  const css = useMemo(() => {
    const ids = marks.flatMap((m) => m.words.map((id) => `.tr-doc #tw-${CSS.escape(id)}`));
    return ids.length ? `${ids.join(",")}{background-image:linear-gradient(to right,var(--color-comment) 0 2px,transparent 2px 4px);background-size:4px 1.5px;background-repeat:repeat-x;background-position:0 100%}` : "";
  }, [marks]);

  useLayoutEffect(() => {
    const marked: HTMLElement[] = [];
    for (const m of marks) {
      for (const id of m.words) {
        const el = document.getElementById(`tw-${id}`);
        if (!el) continue;
        el.dataset.tip = m.tip;
        el.dataset.comment = m.comment;
        marked.push(el);
      }
    }
    return () => {
      for (const el of marked) {
        delete el.dataset.tip;
        delete el.dataset.comment;
      }
    };
  }, [marks]);

  useEffect(() => {
    const open = (e: MouseEvent) => {
      const id = e.target instanceof Element ? e.target.closest<HTMLElement>(".tr-doc [data-comment]")?.dataset.comment : undefined;
      if (id) selectComment(id);
    };
    document.addEventListener("dblclick", open);
    return () => document.removeEventListener("dblclick", open);
  }, []);

  return <style>{css}</style>;
}
