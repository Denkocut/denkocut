// SPDX-License-Identifier: AGPL-3.0-only
// Without the cloud, signed out or on Free it isn't drawn: the locked card and
// the sign-in line above it already say so. Nothing moves: a review arriving
// replaces the line in place.

import { useShallow } from "zustand/react/shallow";
import { useAgent } from "../../agent/store";
import { canUse, useCloudSession } from "../../cloud";
import { clockShort, plural } from "../../lib/format";
import { movePlayhead } from "../../state/playback";
import { Spinner } from "../../ui/bits";
import { Button } from "../../ui/Button";
import { AREA_LABELS, askAgentToFixNotes, checkCut, MAX_COMPARED, useCritic, type CriticNote, type CriticReview } from "./criticStore";
import { fixBlocked } from "./cloudReview";
import { useVersions } from "./store";

function timeText(n: CriticNote): string {
  return n.end !== null && n.end > n.at ? `${clockShort(n.at)}–${clockShort(n.end)}` : clockShort(n.at);
}

function Note({ n }: { n: CriticNote }) {
  const time = timeText(n);
  const area = AREA_LABELS[n.area] ?? n.area;
  return (
    <li className="rv-n">
      <div className="rv-top">
        <button type="button" className="rv-tc" aria-label={`Move the playhead to ${clockShort(n.at)}`} onClick={() => movePlayhead(n.at)}>
          {time}
        </button>
        <span className="rv-n-area">{area}</span>
        <span className={n.severity === "fix" ? "rv-sev fix" : "rv-sev"}>{n.severity === "fix" ? "Fix" : "Consider"}</span>
      </div>
      <p className="rv-text">{n.problem}</p>
      <p className="rv-quote">
        <span className="sr-only">Suggested change: </span>
        {n.fix}
      </p>
    </li>
  );
}

function Review({ review, names }: { review: CriticReview; names: Record<string, string> }) {
  const blocked = useAgent(() => fixBlocked());
  const checking = useCritic((s) => s.checking !== null);
  const fixes = review.notes.filter((n) => n.severity === "fix").length;
  const compared = review.compared;
  const best = compared?.best ? (names[compared.best] ?? compared.best) : null;

  return (
    <div className="rv-crit">
      <div className="rv-score">
        <span className="rv-score-n">{review.score}</span>
        <span className="rv-score-of">/ 100</span>
        <span className="rv-score-v">{review.verdict === "ready" ? "Ready" : "Needs work"}</span>
      </div>
      {review.stale && <p className="rv-crit-stale">Checked before the latest changes.</p>}
      <p className="rv-text">{review.summary}</p>
      {compared && best && (
        <p className="rv-text">
          {compared.best === review.version ? "Best of the versions compared." : `${best} scored best.`} {compared.why_best}
        </p>
      )}
      {review.notes.length > 0 && (
        <ul className="rv-notes" aria-label={`The critic’s notes on ${review.name}`}>
          {review.notes.map((n, i) => (
            <Note key={`${n.at}-${i}`} n={n} />
          ))}
        </ul>
      )}
      <div className="rv-acts">
        {fixes > 0 && (
          <Button className="rv-act" icon="robot" disabled={blocked} onClick={() => void askAgentToFixNotes(review)}>
            {fixes === 1 ? "Ask the agent to fix it" : "Ask the agent to fix these"}
          </Button>
        )}
        <Button variant="ghost" className="rv-act" disabled={checking ? "Checking the cut" : false} onClick={() => void checkCut()}>
          Check again
        </Button>
      </div>
    </div>
  );
}

export function Critic() {
  const session = useCloudSession();
  const { versions, current } = useVersions(useShallow((s) => ({ versions: s.versions, current: s.current })));
  const { reviews, checking, error } = useCritic(useShallow((s) => ({ reviews: s.reviews, checking: s.checking, error: s.error })));
  if (!canUse(session, "critic")) return null;

  const names = Object.fromEntries(versions.map((v) => [v.id, v.name]));
  const here = current ? reviews[current] : undefined;
  const compare = canUse(session, "compareCuts") && versions.length > 1;
  const tooMany = versions.length > MAX_COMPARED;
  const showCheck = !here && !checking && !error;
  const showCompare = compare && !checking;
  const checkingText = checking && checking.length > 1 ? `Comparing ${plural(checking.length, "version", "versions")}…` : "Checking the cut…";

  let body;
  if (checking) {
    body = (
      <p className="rv-loading" role="status">
        <Spinner small />
        {checkingText} This takes a few minutes; keep editing meanwhile.
      </p>
    );
  } else if (error) {
    body = (
      <div className="rv-status" role="alert">
        <p className="rv-status-title">Couldn’t check the cut</p>
        <p>{error}</p>
        <Button onClick={() => void checkCut()}>Try again</Button>
      </div>
    );
  } else if (here) {
    body = <Review review={here} names={names} />;
  } else {
    body = <p className="rv-empty">Scores the cut and lists what to fix, before anyone sees it.</p>;
  }

  return (
    <section className="rv-critic" aria-labelledby="rv-critic-title">
      <h3 id="rv-critic-title" className="group-label">
        Critic
      </h3>
      {body}
      {(showCheck || showCompare) && (
        <div className="rv-crit-acts">
          {showCheck && <Button onClick={() => void checkCut()}>Check this cut</Button>}
          {showCompare && (
            <Button
              variant="ghost"
              disabled={tooMany ? `Compare up to ${MAX_COMPARED} versions: ask the agent which ones` : false}
              onClick={() => void checkCut(versions.map((v) => v.id))}
            >
              Compare versions
            </Button>
          )}
        </div>
      )}
    </section>
  );
}
