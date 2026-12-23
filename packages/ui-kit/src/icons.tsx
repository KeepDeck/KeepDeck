/**
 * The app's stroke-icon set: tiny inline SVGs on the shared 24-unit grid,
 * drawn with the current text color so buttons tint them via CSS. Icon-only
 * buttons must carry their own `title`/`aria-label` — the icons are
 * decorative (`aria-hidden`).
 */

const iconProps = {
  viewBox: "0 0 24 24",
  width: 13,
  height: 13,
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 2,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
  "aria-hidden": true,
};

/** Expand-to-fill (enter fullscreen). */
export function MaximizeIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="15 3 21 3 21 9" />
      <polyline points="9 21 3 21 3 15" />
      <line x1="21" y1="3" x2="14" y2="10" />
      <line x1="3" y1="21" x2="10" y2="14" />
    </svg>
  );
}

/** Restore / un-maximize — MaximizeIcon's arrows turned inward: the bar is
 * MinimizeIcon's alone, which stands beside this one in a pane's header. */
export function RestoreIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="20 10 14 10 14 4" />
      <polyline points="4 14 10 14 10 20" />
      <line x1="14" y1="10" x2="21" y2="3" />
      <line x1="10" y1="14" x2="3" y2="21" />
    </svg>
  );
}

export function CloseIcon() {
  return (
    <svg {...iconProps}>
      <line x1="18" y1="6" x2="6" y2="18" />
      <line x1="6" y1="6" x2="18" y2="18" />
    </svg>
  );
}

/** Add — drawn, not typed: a typed "+" sits where the font's metrics put
 * it, which is below the middle of any box it is centred in. */
export function PlusIcon() {
  return (
    <svg {...iconProps}>
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

/** The archive — a box under its lid, where what is put away is kept: the
 * strip's door into the archived workspaces. */
export function ArchiveIcon() {
  return (
    <svg {...iconProps}>
      <rect x="2" y="3" width="20" height="5" rx="1" />
      <path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8" />
      <path d="M10 12h4" />
    </svg>
  );
}

/** Back out of a drilled-in view to its list — a left chevron. The same
 * glyph the git plugin draws for its drill-back rows; drill-in navigation
 * backs out at the top LEFT, it does not "close". Also the step back of a
 * pager (Statistics' earlier week), beside ForwardIcon. */
export function BackIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="15 18 9 12 15 6" />
    </svg>
  );
}

/** BackIcon's mirror — a right chevron: a pager's step forward. */
export function ForwardIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="9 18 15 12 9 6" />
    </svg>
  );
}

/** Minimize — the conventional window-control underscore (a single bottom
 * line). */
export function MinimizeIcon() {
  return (
    <svg {...iconProps}>
      <line x1="6" y1="18" x2="18" y2="18" />
    </svg>
  );
}

/** Git branch — identifies the currently observed branch in pane chrome
 * (Lucide `git-branch`, ISC). */
export function GitBranchIcon() {
  return (
    <svg {...iconProps}>
      <line x1="6" y1="3" x2="6" y2="15" />
      <circle cx="18" cy="6" r="3" />
      <circle cx="6" cy="18" r="3" />
      <path d="M18 9a9 9 0 0 1 -9 9" />
    </svg>
  );
}

/** Two figures — the team mark in pane chrome (Lucide `users`, ISC). Reads
 * as "more than one of you" at chip size, which is the whole message. */
export function UsersIcon() {
  return (
    <svg {...iconProps}>
      <path d="M16 21v-2a4 4 0 0 0 -4 -4H6a4 4 0 0 0 -4 4v2" />
      <circle cx="9" cy="7" r="4" />
      <path d="M22 21v-2a4 4 0 0 0 -3 -3.87" />
      <path d="M16 3.13a4 4 0 0 1 0 7.75" />
    </svg>
  );
}

/** Lightning bolt — the YOLO-mode warning mark in pane chrome (Lucide `zap`,
 * ISC). Tight viewBox: unlike an emoji it centers exactly in chip anatomy. */
export function BoltIcon() {
  return (
    <svg {...iconProps}>
      <polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2" />
    </svg>
  );
}

/** Collapse-direction chevron (dropdown state). */
export function ChevronDownIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="6 9 12 15 18 9" />
    </svg>
  );
}

/** ChevronDownIcon's mirror — an up chevron: a step up, to what came
 * before (the find bar's previous match). */
export function ChevronUpIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="6 15 12 9 18 15" />
    </svg>
  );
}

/** Edit — the conventional pencil (Lucide `pencil`, ISC). */
export function EditIcon() {
  return (
    <svg {...iconProps}>
      <path d="M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" />
    </svg>
  );
}

/** Run — the conventional play triangle (run presets). */
export function PlayIcon() {
  return (
    <svg {...iconProps}>
      <polygon points="6 4 20 12 6 20 6 4" />
    </svg>
  );
}

/** Filled play — a state glyph's ACTION face (run/run-again on hover). */
export function PlayFillIcon() {
  return (
    <svg {...iconProps} fill="currentColor" strokeWidth={0} width={11} height={11}>
      <polygon points="6 4 20 12 6 20 6 4" />
    </svg>
  );
}

/** Filled stop square — the running glyph's ACTION face. */
export function StopFillIcon() {
  return (
    <svg {...iconProps} fill="currentColor" strokeWidth={0} width={10} height={10}>
      <rect x="5" y="5" width="14" height="14" rx="1.5" />
    </svg>
  );
}

/** Arrow driving into the next fixed slot — "use the next available one"
 * (Lucide `arrow-right-to-line`, ISC). */
export function NextIcon() {
  return (
    <svg {...iconProps}>
      <path d="M17 12H3" />
      <path d="m11 18 6-6-6-6" />
      <path d="M21 5v14" />
    </svg>
  );
}

/** An arrow into what stands beside it (Lucide `arrow-right`, ISC). */
export function IntoIcon() {
  return (
    <svg {...iconProps}>
      <path d="M5 12h14" />
      <path d="m12 5 7 7-7 7" />
    </svg>
  );
}

/** An arrow up and out — go to the thing named beside it (Lucide
 * `arrow-up-right`, ISC). */
export function GoToIcon() {
  return (
    <svg {...iconProps}>
      <path d="M7 7h10v10" />
      <path d="M7 17 17 7" />
    </svg>
  );
}

/** A closed padlock — held by something else (Lucide `lock`, ISC). */
export function LockIcon() {
  return (
    <svg {...iconProps}>
      <rect width="18" height="11" x="3" y="11" rx="2" />
      <path d="M7 11V7a5 5 0 0 1 10 0v4" />
    </svg>
  );
}

/** Two plug halves closing the gap — attach to something already running,
 * the dev-tool attach/connect idiom (Tabler `plug-connected`, MIT). */
export function AttachIcon() {
  return (
    <svg {...iconProps}>
      <path d="M7 12l5 5l-1.5 1.5a3.536 3.536 0 1 1 -5 -5l1.5 -1.5" />
      <path d="M17 12l-5 -5l1.5 -1.5a3.536 3.536 0 1 1 5 5l-1.5 1.5" />
      <path d="M3 21l2.5 -2.5" />
      <path d="M18.5 5.5l2.5 -2.5" />
      <path d="M10 11l-2 2" />
      <path d="M13 14l-2 2" />
    </svg>
  );
}

/** Keyboard — the "send input to this process" toggle on the run log
 * (Lucide `keyboard`, ISC), simplified to stay legible at 13px. */
export function KeyboardIcon() {
  return (
    <svg {...iconProps}>
      <rect x="2" y="6" width="20" height="12" rx="2" />
      <path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01" />
      <path d="M8 14h8" />
    </svg>
  );
}

/** Chosen: the check mark before a row of a list several are picked from. */
export function CheckIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="20 6 9 17 4 12" />
    </svg>
  );
}

/** Two curved arrows chasing each other — the universal refresh/rescan glyph
 * (Feather `refresh-cw`, MIT). */
export function RefreshIcon() {
  return (
    <svg {...iconProps}>
      <polyline points="23 4 23 10 17 10" />
      <polyline points="1 20 1 14 7 14" />
      <path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15" />
    </svg>
  );
}

/** A bell — the notification center's face in the top bar (Feather `bell`,
 * MIT). */
export function BellIcon() {
  return (
    <svg {...iconProps}>
      <path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9" />
      <path d="M13.73 21a2 2 0 0 1-3.46 0" />
    </svg>
  );
}

/** A chevron pointing right, drawn CENTRED in its box — the mark of a thing
 * that opens (a plugin's sections, the bar's breadcrumb), which the
 * owner turns with CSS rather than swapping for a down chevron.
 *
 * ONE mark, turned. Two characters — a right chevron and a down one — are
 * drawn by the font at different weights and on different baselines, so
 * they read as two marks swapping rather than as one turning. And it is
 * drawn, not typed: a typed "›" sits where the character's metrics put it,
 * not in the middle of the em, so rotating it swings the ink around a
 * point nowhere near the middle of what you see. Here the vertex is placed
 * by hand at the box's centre, so a rotation about `50% 50%` turns the
 * mark on the spot the eye reads as its middle. Its own size and weight,
 * not the set's: a mark that turns wants a heavier stroke than a static
 * one to keep its presence mid-turn. */
export function ChevronIcon() {
  return (
    <svg
      viewBox="0 0 24 24"
      width={12}
      height={12}
      fill="none"
      stroke="currentColor"
      strokeWidth={2.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d="M9 5l7 7-7 7" />
    </svg>
  );
}
