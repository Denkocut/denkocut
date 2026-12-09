// SPDX-License-Identifier: AGPL-3.0-only

import { useApp } from "../state/store";
import { MediaPanel } from "../panels/media/MediaPanel";
import { TranscriptPanel } from "../panels/transcript/TranscriptPanel";
import { CaptionsPanel } from "../panels/captions/CaptionsPanel";
import { ChangesPanel } from "../panels/changes/ChangesPanel";
import { ReviewPanel } from "../panels/review/ReviewPanel";
import { InspectorPanel } from "../panels/inspector/InspectorPanel";
import { ColorPanel } from "../panels/color/ColorPanel";
import { BrollPanel } from "../panels/broll/BrollPanel";
import { AudioPanel } from "../panels/audio/AudioPanel";

export function SidePanel() {
  const tab = useApp((s) => s.tab);
  if (tab === "media") return <MediaPanel />;
  if (tab === "transcript") return <TranscriptPanel />;
  if (tab === "captions") return <CaptionsPanel />;
  if (tab === "broll") return <BrollPanel />;
  if (tab === "changes") return <ChangesPanel />;
  if (tab === "review") return <ReviewPanel />;
  if (tab === "inspector") return <InspectorPanel />;
  if (tab === "color") return <ColorPanel />;
  return <AudioPanel />;
}
