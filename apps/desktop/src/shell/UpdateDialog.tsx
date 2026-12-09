// SPDX-License-Identifier: AGPL-3.0-only

import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Prose } from "../ui/Prose";
import { installNow, skipForNow, useUpdate } from "../state/updates";

export function UpdateDialog() {
  const { phase, version, notes, done, total } = useUpdate();
  const downloading = phase === "downloading";
  const failed = phase === "failed";
  const doneOf = total ? `${Math.floor(done / 1e6)} of ${Math.ceil(total / 1e6)} MB` : `${Math.floor(done / 1e6)} MB`;

  const footer = failed ? (
    <>
      <span className="dialog-foot-note" role="alert">
        Couldn’t download the update. Check your connection and try again.
      </span>
      <Button variant="ghost" onClick={skipForNow}>
        Not now
      </Button>
      <Button variant="primary" onClick={() => void installNow()}>
        Try again
      </Button>
    </>
  ) : (
    <Button variant="primary" disabled={downloading ? "Updating…" : false} onClick={() => void installNow()}>
      Update and restart
    </Button>
  );

  return (
    <Dialog
      open={phase !== "none"}
      title={`DenkoCut ${version} is ready`}
      description="This update is required. Your edits are saved as you go, so nothing is lost when DenkoCut restarts."
      width={460}
      footer={footer}
    >
      {notes && (
        <section aria-label="What’s new">
          <Prose text={notes} />
        </section>
      )}
      {downloading && (
        <div className="settings-download">
          <span role="status">Downloading: {doneOf}</span>
          <div
            className="settings-meter"
            role="progressbar"
            aria-label="Downloading the update"
            aria-valuemin={0}
            aria-valuemax={total ?? undefined}
            aria-valuenow={total ? done : undefined}
            aria-valuetext={doneOf}
          >
            <span style={{ transform: `scaleX(${total ? Math.min(1, done / total) : 0})` }} />
          </div>
        </div>
      )}
    </Dialog>
  );
}
