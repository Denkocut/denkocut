// SPDX-License-Identifier: AGPL-3.0-only
// Parts with class "f" are fills that a selected or pressed state brings up
// (outline by default, fill when on).

import type { ReactElement } from "react";

type Glyph = { grid: 12 | 16 | 20; body: ReactElement };

const g16 = (body: ReactElement): Glyph => ({ grid: 16, body });
const g20 = (body: ReactElement): Glyph => ({ grid: 20, body });
const g12 = (body: ReactElement): Glyph => ({ grid: 12, body });

const ROBOT = (
  <>
    <rect x="3" y="5.5" width="10" height="7.5" rx="2" />
    <path d="M8 5.5V3M6 8.75v1M10 8.75v1M1.75 8.5v2M14.25 8.5v2" />
    <circle cx="8" cy="2.4" r=".8" />
  </>
);

const GLYPHS = {
  media: g20(
    <>
      <rect className="f" x="2.75" y="4.25" width="14.5" height="11.5" rx="2.25" />
      <path d="M8.5 8.1v3.8l3.3-1.9z" />
    </>,
  ),
  transcript: g20(
    <>
      <rect className="f" x="3.25" y="2.75" width="13.5" height="14.5" rx="2.25" />
      <path d="M6.5 7h7M6.5 10h7M6.5 13h4" />
    </>,
  ),
  captions: g20(
    <>
      <rect className="f" x="2.5" y="4.25" width="15" height="11.5" rx="2.25" />
      <path d="M8.6 8.3a1.9 1.9 0 100 3.4M13.6 8.3a1.9 1.9 0 100 3.4" />
    </>,
  ),
  broll: g20(
    <>
      <rect className="f" x="2.75" y="6.25" width="11.5" height="10" rx="2.25" />
      <path d="M6.75 3.75h8.25a2.25 2.25 0 012.25 2.25v7.25" />
    </>,
  ),
  changes: g20(
    <>
      <circle className="f" cx="10" cy="10" r="7" />
      <path d="M7.2 10.2l1.9 1.9 3.7-4" />
    </>,
  ),
  review: g20(
    <path
      className="f"
      d="M4.25 4.5h11.5a1.75 1.75 0 011.75 1.75v6.5a1.75 1.75 0 01-1.75 1.75H9.5l-3.75 2.75V14.5h-1.5A1.75 1.75 0 012.5 12.75v-6.5A1.75 1.75 0 014.25 4.5z"
    />,
  ),
  inspector: g20(
    <>
      <path d="M4 6h12M4 14h12" />
      <circle className="f" cx="8" cy="6" r="2" />
      <circle className="f" cx="12.5" cy="14" r="2" />
    </>,
  ),
  color: g20(<path className="f" d="M10 2.75c3 3.4 4.75 6 4.75 8.4a4.75 4.75 0 01-9.5 0c0-2.4 1.75-5 4.75-8.4z" />),
  audio: g20(<path d="M3.5 8.5v3M6.75 6v8M10 3.5v13M13.25 6.5v7M16.5 8.5v3" />),

  robot: g16(ROBOT),
  share: g16(
    <>
      <circle cx="6" cy="5.5" r="2.25" />
      <path d="M2 13c.4-2.3 2-3.5 4-3.5s3.6 1.2 4 3.5" />
      <path d="M12 5.5v4M10 7.5h4" />
    </>,
  ),
  support: g16(
    <>
      <circle cx="8" cy="8" r="5.75" />
      <circle cx="8" cy="8" r="2.5" />
      <path d="M9.77 6.23l2.3-2.3M6.23 6.23l-2.3-2.3M6.23 9.77l-2.3 2.3M9.77 9.77l2.3 2.3" />
    </>,
  ),
  export: g16(
    <>
      <path d="M8 10V2.5M5 5.5l3-3 3 3" />
      <path d="M3 9.5v3a1 1 0 001 1h8a1 1 0 001-1v-3" />
    </>,
  ),
  history: g16(
    <>
      <circle cx="8" cy="8" r="5.75" />
      <path d="M8 5v3.2l2 1.3" />
    </>,
  ),
  import: g16(
    <>
      <path d="M8 2.5V10M5 7l3 3 3-3" />
      <path d="M3 9.5v3a1 1 0 001 1h8a1 1 0 001-1v-3" />
    </>,
  ),
  plus: g16(<path d="M8 3.5v9M3.5 8h9" />),
  minus: g16(<path d="M3.5 8h9" />),
  more: g16(
    <>
      <circle cx="3.75" cy="8" r=".75" />
      <circle cx="8" cy="8" r=".75" />
      <circle cx="12.25" cy="8" r=".75" />
    </>,
  ),
  plusSmall: g12(<path d="M6 2v8M2 6h8" />),
  close: g16(<path d="M4.5 4.5l7 7M11.5 4.5l-7 7" />),
  check: g16(<path d="M3.5 8.5l3 3 6-7" />),
  caretDown: g16(<path d="M4 6l4 4 4-4" />),
  chevronLeft: g16(<path d="M10 4L6 8l4 4" />),
  chevronRight: g16(<path d="M6 4l4 4-4 4" />),
  folder: g16(<path d="M2 4.75C2 3.78 2.78 3 3.75 3h2.6l1.5 1.75h4.4c.97 0 1.75.78 1.75 1.75v4.75c0 .97-.78 1.75-1.75 1.75h-8.5C2.78 13 2 12.22 2 11.25z" />),
  // A project kept in the cloud (sync): one rounded cloud, its base flat on the 12.5 line.
  cloud: g16(<path d="M4.5 12.5a2.75 2.75 0 01-.4-5.47A4 4 0 0111.8 6a3.25 3.25 0 01.2 6.5z" />),
  file: g16(
    <>
      <path d="M4 2.5h5l3 3v8H4z" />
      <path d="M9 2.5v3h3" />
    </>,
  ),
  pause: g16(<path d="M6 4v8M10 4v8" />),
  resume: g16(<path d="M5 3.5v9l7.5-4.5z" />),
  trash: g16(<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.2c.1.7.6 1.3 1.4 1.3h3c.8 0 1.3-.6 1.4-1.3l.6-8.2" />),
  lock: g16(
    <>
      <rect x="3.5" y="7" width="9" height="6.5" rx="1.5" />
      <path d="M5.5 7V5.2a2.5 2.5 0 015 0V7" />
    </>,
  ),
  unlock: g16(
    <>
      <rect x="3.5" y="7" width="9" height="6.5" rx="1.5" />
      <path d="M5.5 7V5.2a2.5 2.5 0 014.8-1" />
    </>,
  ),
  eye: g16(
    <>
      <path d="M1.5 8s2.5-4.5 6.5-4.5S14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z" />
      <circle cx="8" cy="8" r="2" />
    </>,
  ),
  eyeOff: g16(
    <>
      <path d="M1.5 8s2.5-4.5 6.5-4.5S14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z" />
      <path d="M3 13L13 3" />
    </>,
  ),
  speaker: g16(
    <>
      <path d="M2.5 6h2.5l3.5-2.5v9L5 10H2.5z" />
      <path d="M11 6a3 3 0 010 4M12.8 4.5a5.2 5.2 0 010 7" />
    </>,
  ),
  speakerOff: g16(
    <>
      <path d="M2.5 6h2.5l3.5-2.5v9L5 10H2.5z" />
      <path d="M11 6.5l3 3M14 6.5l-3 3" />
    </>,
  ),
  trackVideo: g16(
    <>
      <rect x="1.75" y="4" width="9" height="8" rx="1.75" />
      <path d="M10.75 7l3.5-2v6l-3.5-2z" />
    </>,
  ),
  trackAudio: g16(<path d="M2.5 7v2M5 5v6M7.5 3v10M10 5.5v5M12.5 7v2" />),

  play: g16(<path className="solid" d="M4.5 2.8v10.4c0 .6.6.9 1.1.6l8-5.2a.7.7 0 000-1.2l-8-5.2c-.5-.3-1.1 0-1.1.6z" />),
  playPause: g16(
    <>
      <rect className="solid" x="3.5" y="2.5" width="3" height="11" rx="1" />
      <rect className="solid" x="9.5" y="2.5" width="3" height="11" rx="1" />
    </>,
  ),
  prevChange: g16(
    <>
      <path d="M4 3.5v9" />
      <path className="f solid" d="M12.5 4v8l-6-4z" />
    </>,
  ),
  nextChange: g16(
    <>
      <path d="M12 3.5v9" />
      <path className="f solid" d="M3.5 4v8l6-4z" />
    </>,
  ),
  fullscreen: g16(<path d="M3 6V3h3M10 3h3v3M13 10v3h-3M6 13H3v-3" />),

  undo: g16(
    <>
      <path d="M6 4.5L3 7.5l3 3" />
      <path d="M3.5 7.5H10a3 3 0 010 6H8" />
    </>,
  ),
  redo: g16(
    <>
      <path d="M10 4.5l3 3-3 3" />
      <path d="M12.5 7.5H6a3 3 0 000 6h2" />
    </>,
  ),
  select: g16(<path className="f" d="M4 2.5l8.5 5.2-3.7.9 2 3.8-1.6.8-2-3.8L4 12z" />),
  cut: g16(
    <>
      <circle className="f" cx="4.5" cy="4.5" r="1.9" />
      <circle className="f" cx="4.5" cy="11.5" r="1.9" />
      <path d="M6.1 5.6L13 12.5M6.1 10.4L13 3.5" />
    </>,
  ),
  ripple: g16(
    <>
      <path d="M6.5 3H4.5v10h2" />
      <path d="M8.5 8h5M11.5 6l2 2-2 2" />
    </>,
  ),
  slip: g16(
    <>
      <rect className="f" x="2.5" y="4.5" width="11" height="7" rx="1.5" />
      <path d="M6 6.5L4.5 8 6 9.5M10 6.5L11.5 8 10 9.5" />
    </>,
  ),
  split: g16(
    <>
      <path d="M8 2v12" />
      <path d="M5.5 5H2.5v6h3M10.5 5h3v6h-3" />
    </>,
  ),
  rippleDelete: g16(
    <>
      <rect x="2" y="5" width="3.5" height="6" rx="1" />
      <rect x="10.5" y="5" width="3.5" height="6" rx="1" />
      <path d="M7 8h2" />
    </>,
  ),
  closeGaps: g16(
    <>
      <rect x="1.75" y="5" width="4.5" height="6" rx="1" />
      <rect x="9.75" y="5" width="4.5" height="6" rx="1" />
      <path d="M6.25 8h3.5M8.5 6.75L9.75 8 8.5 9.25" />
    </>,
  ),
  transition: g16(<path className="f" d="M2.5 4.5l5.5 3.5-5.5 3.5zM13.5 4.5L8 8l5.5 3.5z" />),
  speed: g16(
    <>
      <path d="M2.75 11.5a5.25 5.25 0 1110.5 0" />
      <path d="M8 11.5l2.6-3.6" />
    </>,
  ),
  snap: g16(<path className="f" d="M4 2.5v5.5a4 4 0 008 0V2.5h-2.5v5.5a1.5 1.5 0 01-3 0V2.5z" />),
  link: g16(
    <>
      <path d="M6.8 9.2l2.4-2.4" />
      <path d="M7.2 5.3l1-1a2.6 2.6 0 013.6 3.6l-1 1M8.8 10.7l-1 1a2.6 2.6 0 01-3.6-3.6l1-1" />
    </>,
  ),
  marker: g16(
    <>
      <path className="f" d="M4.5 2.5h7v6L8 12 4.5 8.5z" />
      <path d="M8 12v1.5" />
    </>,
  ),
  zoomOut: g16(
    <>
      <circle cx="7" cy="7" r="4.25" />
      <path d="M10.2 10.2l3.3 3.3M5 7h4" />
    </>,
  ),
  zoomIn: g16(
    <>
      <circle cx="7" cy="7" r="4.25" />
      <path d="M10.2 10.2l3.3 3.3M5 7h4M7 5v4" />
    </>,
  ),
  fit: g16(<path d="M3 6V3h3M10 3h3v3M13 10v3h-3M6 13H3v-3" />),
  keyframe: g12(<path d="M6 1.75L10.25 6 6 10.25 1.75 6z" />),

  serviceClaude: g16(<path d="M8 2.5v11M2.5 8h11M4.1 4.1l7.8 7.8M11.9 4.1l-7.8 7.8" />),
  serviceTerminal: g16(
    <>
      <rect x="2" y="3" width="12" height="10" rx="2" />
      <path d="M5 7l2 1.5L5 10M8.5 10.5h2.5" />
    </>,
  ),
  serviceRouter: g16(
    <>
      <circle cx="4" cy="8" r="1.75" />
      <circle cx="12" cy="4" r="1.75" />
      <circle cx="12" cy="12" r="1.75" />
      <path d="M5.6 7.2L10.4 4.8M5.6 8.8l4.8 2.4" />
    </>,
  ),
  serviceComputer: g16(
    <>
      <rect x="2" y="3" width="12" height="8" rx="1.5" />
      <path d="M6 13.5h4M8 11v2.5" />
    </>,
  ),
  servicePlug: g16(<path d="M6 2.5v3M10 2.5v3M4.5 5.5h7v2.5a3.5 3.5 0 01-7 0zM8 11.5v2" />),
} satisfies Record<string, Glyph>;

export type IconName = keyof typeof GLYPHS;

/** A decorative icon: the button or label around it carries the name. */
export function Icon({ name, size, className }: { name: IconName; size?: number; className?: string }) {
  const glyph: Glyph = GLYPHS[name];
  const px = size ?? glyph.grid;
  return (
    <svg
      className={className ? `icon ${className}` : "icon"}
      viewBox={`0 0 ${glyph.grid} ${glyph.grid}`}
      width={px}
      height={px}
      aria-hidden="true"
      focusable="false"
    >
      {glyph.body}
    </svg>
  );
}

export const RobotGlyph = ROBOT;
