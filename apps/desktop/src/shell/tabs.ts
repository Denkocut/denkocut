// SPDX-License-Identifier: AGPL-3.0-only
// The nine side-panel tabs, in rail order.

import type { Tab } from "../state/prefs";
import type { IconName } from "../ui/Icon";

export const TAB_LABELS: Record<Tab, string> = {
  media: "Media",
  transcript: "Transcript",
  captions: "Captions",
  broll: "B-roll",
  changes: "Changes",
  review: "Review",
  inspector: "Inspector",
  color: "Color",
  audio: "Audio",
};

export const TAB_ICONS: Record<Tab, IconName> = {
  media: "media",
  transcript: "transcript",
  captions: "captions",
  broll: "broll",
  changes: "changes",
  review: "review",
  inspector: "inspector",
  color: "color",
  audio: "audio",
};
