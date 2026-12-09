// SPDX-License-Identifier: AGPL-3.0-only
// Pins follow their words through edits. Nothing here animates or re-renders
// during playback.

import { useMemo } from "react";
import { avatarHue } from "../cloud/rules";
import { clip as shorten, clockShort } from "../lib/format";
import { groupComments, initial } from "../panels/review/comments";
import { selectComment, useReview, useReviewSync } from "../panels/review/cloudReview";
import { movePlayhead } from "../state/playback";
import { useApp } from "../state/store";
import "../styles/review.css";

export function CommentPins({ pps }: { pps: number }) {
  const { comments: on } = useReviewSync();
  const comments = useReview((s) => s.comments);
  const selected = useReview((s) => s.selected);
  const timeline = useApp((s) => s.timeline);
  const open = useMemo(() => (on ? groupComments(comments, timeline).open : []), [on, comments, timeline]);

  return (
    <>
      {open.map(({ comment: c, placed }) => {
        const name = c.author.name.trim() || "Someone";
        const where = placed.cut ? `${clockShort(placed.at)}, words cut` : clockShort(placed.at);
        return (
          <button
            key={c.id}
            type="button"
            className={selected === c.id ? "cpin on" : "cpin"}
            style={{ left: Math.max(7, placed.at * pps), background: `oklch(0.74 0.11 ${avatarHue(c.author.color, c.author.id)})` }}
            aria-label={`Comment by ${name} at ${where}: ${shorten(c.text, 200)}`}
            data-tip={`${name}, ${where}: ${shorten(c.text, 140)}`}
            data-item={`comment-${c.id}`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={() => {
              movePlayhead(placed.at);
              selectComment(c.id);
            }}
          >
            <span aria-hidden="true">{initial(name)}</span>
          </button>
        );
      })}
    </>
  );
}
