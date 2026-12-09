// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { changedHere, heldBy, storageLine, syncedLine, transferLine, uploadAsk, type SyncStatus } from "./syncModel";

const status = (holds: SyncStatus["sync"] extends infer S ? (S extends { holds: infer H } ? H : never) : never): SyncStatus => ({
  shared: true,
  computer: "k3f9qz",
  format_version: 4,
  sync: { key: "talk", last: null, waiting: 0, holds },
});

describe("sync", () => {
  it("names who else is editing the current version until their hold lapses", () => {
    const s = status([{ version: "main", user: { name: "Sam" }, until: 1000 }]);
    expect(heldBy(s, "main", 999)?.user.name).toBe("Sam");
    expect(heldBy(s, "main", 1000)).toBeNull();
    expect(heldBy(s, "alt1-k3f9qz", 999)).toBeNull();
    expect(heldBy({ ...s, sync: null }, "main", 999)).toBeNull();
  });

  it("shows footage transfers in the top bar, and nothing for the quick steps", () => {
    expect(transferLine("Uploading broll take 2.mp4: 40%")).toBe("Uploading broll take 2.mp4 · 40%");
    expect(transferLine("Downloading a.mov: 100%")).toBe("Downloading a.mov · 100%");
    expect(transferLine("Sending changes …")).toBeNull();
  });

  it("reads storage in the plans' GB and when it last synced", () => {
    const gb = 1024 ** 3;
    expect(storageLine({ used: 12.44 * gb, quota: 100 * gb })).toBe("12.4 GB of 100 GB used");
    expect(storageLine({ used: 0, quota: 150 * gb })).toBe("0 GB of 150 GB used");
    expect(storageLine({ used: 11 * 1024 ** 2, quota: 100 * gb })).toBe("11 MB of 100 GB used");
    const now = Date.parse("2026-12-08T12:00:00Z");
    expect(syncedLine(null, now)).toBe("Not synced yet");
    expect(syncedLine("2026-12-08T11:59:30Z", now)).toBe("Synced just now");
    expect(syncedLine("2026-12-08T11:55:00Z", now)).toBe("Synced 5 minutes ago");
    expect(syncedLine("2026-12-08T09:00:00Z", now)).toBe("Synced 3 hours ago");
    expect(syncedLine("2026-12-07T09:00:00Z", now)).toBe("Synced yesterday");
  });

  it("re-reads the project only when another computer changed something", () => {
    const quiet = { moved: [], received: 0, new_media: [], files_received: 0, footage_sent: [], footage_received: [], footage_pending: 0, footage_waiting: ["a.mp4: not uploaded yet"] };
    expect(changedHere(quiet)).toBe(false);
    expect(changedHere({ ...quiet, received: 2 })).toBe(true);
    expect(changedHere({ ...quiet, moved: [{ from: "main", to: "alt2-k3f9qz" }] })).toBe(true);
  });

  it("says what turning sync on uploads, and when it doesn't fit, before anything goes", () => {
    const GB = 1024 ** 3;
    const ask = (bytes: number, used: number) => uploadAsk({ would_upload: { files: 2, bytes }, storage: { used: used * GB, quota: 100 * GB } });
    expect(ask(14.2 * GB, 0)).toEqual({ size: "14.2 GB", left: "85.8 GB", quota: "100 GB", fits: true });
    expect(ask(640 * 1024 ** 2, 99.5)).toEqual({ size: "640 MB", left: "512 MB", quota: "100 GB", fits: false });
    expect(ask(20 * GB, 90.9)).toMatchObject({ left: "9.1 GB", fits: false });
    expect(ask(11 * 1024 ** 2, 0)).toMatchObject({ size: "11 MB", left: "99.9 GB", quota: "100 GB" });
    // Footage the account stores already, or none: nothing to ask.
    expect(ask(0, 50)).toBeNull();
  });
});
