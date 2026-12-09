// SPDX-License-Identifier: AGPL-3.0-only

import type { ReactNode } from "react";
import { BrandMark, type BrandName } from "./Brand";
import { RobotGlyph } from "./Icon";

export function PanelHeader({ title, sub, action, id }: { title: string; sub?: ReactNode; action?: ReactNode; id?: string }) {
  return (
    <div className="panel-head">
      <div className="panel-head-text">
        <h2 id={id}>{title}</h2>
        {sub && <span className="panel-sub">{sub}</span>}
      </div>
      {action}
    </div>
  );
}

/** What this place is and how to fill it, with at most one next step. */
export function EmptyState({ title, text, action }: { title: string; text?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <p className="empty-title">{title}</p>
      {text && <p className="empty-text">{text}</p>}
      {action}
    </div>
  );
}

/** One soft colour per person (oklch hue); never violet. Agents use the robot. */
export function Avatar({
  name,
  hue,
  agent,
  brand,
  size = "md",
}: {
  name: string;
  hue?: number;
  agent?: boolean;
  /** For an agent: the mark of what it runs on, in place of the generic one. */
  brand?: BrandName | null;
  size?: "sm" | "md" | "lg";
}) {
  const cls = ["av", size !== "md" ? size : "", !agent && hue !== undefined ? "person" : ""].filter(Boolean).join(" ");
  if (agent && brand) {
    return (
      <span className={`${cls} brand-av`} aria-hidden="true">
        <BrandMark brand={brand} size={size === "lg" ? 22 : size === "sm" ? 14 : 18} />
      </span>
    );
  }
  if (agent) {
    return (
      <span className={cls} aria-hidden="true">
        <svg viewBox="0 0 16 16">{RobotGlyph}</svg>
      </span>
    );
  }
  return (
    <span className={cls} role="img" aria-label={name} style={hue !== undefined ? { background: `oklch(0.74 0.11 ${hue})` } : undefined}>
      {/* By code point, so an emoji or other astral character is never split in half. */}
      {(Array.from(name.trim())[0] ?? "").toUpperCase()}
    </span>
  );
}

export function Spinner({ small }: { small?: boolean }) {
  return <span className={small ? "spinner sm" : "spinner"} aria-hidden="true" />;
}

export { LockedCard } from "./LockedCard";
