// SPDX-License-Identifier: AGPL-3.0-only
// Dev only: Dialogs.tsx renders it only under import.meta.env.DEV.

import { useState } from "react";
import { SelectField } from "../ui/controls";
import { devCloudMode, setDevCloudMode, useCloudSession } from "./index";
import type { MockMode } from "./mock";

const MODES = [
  { value: "off", label: "No cloud (this build)" },
  { value: "signed-out", label: "Signed out" },
  { value: "free", label: "Free" },
  { value: "creator", label: "Creator" },
  { value: "team", label: "Team" },
] as const satisfies readonly { value: MockMode | "off"; label: string }[];

type Mode = (typeof MODES)[number]["value"];

export function DevCloudSwitch() {
  useCloudSession();
  const now = devCloudMode();
  const [, redraw] = useState(0);
  if (now === null) return null;
  const value = (MODES.find((m) => m.value === now)?.value ?? "team") satisfies Mode;
  return (
    <section className="settings-section" aria-labelledby="dev-cloud-h">
      <h3 id="dev-cloud-h">DenkoCut cloud (browser preview only)</h3>
      <SelectField<Mode>
        label="Pretend cloud"
        hideLabel
        options={MODES}
        value={value}
        onChange={(mode) => void setDevCloudMode(mode).then(() => redraw((n) => n + 1))}
      />
      <p className="field-hint">An in-memory cloud with fake people and comments, to see Share, Review and presence on each plan. Same as ?cloud= in the address.</p>
    </section>
  );
}
