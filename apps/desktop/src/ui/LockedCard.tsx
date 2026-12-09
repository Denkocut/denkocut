// SPDX-License-Identifier: AGPL-3.0-only
// No stars, no nagging, no prices.

import { seePlans } from "../cloud";
import { Button } from "./Button";

export function LockedCard({
  title,
  text,
  plan,
  onSeePlans = seePlans,
}: {
  title: string;
  text: string;
  /** Which plan has it, as a sentence: "Comes with Creator and Team." (plansLine in cloud/rules.ts). */
  plan: string;
  /** Defaults to seePlans(); a dialog closes itself first so the toast isn't hidden behind it. */
  onSeePlans?: () => void;
}) {
  return (
    <div className="locked">
      <h3>{title}</h3>
      <p>{text}</p>
      <p className="locked-plan">{plan} Everything you do on your own stays free.</p>
      <Button variant="plan" onClick={onSeePlans}>
        See plans
      </Button>
    </div>
  );
}
