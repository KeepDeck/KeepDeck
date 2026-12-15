import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { MouseEvent } from "react";
import { activityBadge } from "../../presentation/activityBadge";
import { usePaneActivity } from "../../app/usePaneActivity";
import { usePaneRunsYolo } from "../../app/usePaneRunsYolo";
import { NOT_ASKED_YOLO, type PaneYoloStart } from "../../presentation/paneYolo";
import { YoloBadge } from "../../ui/badges";
import { trayChipFrame, trayChipStatus, type TrayChipStatus } from "../../presentation/trayView";
import type { GitBadge } from "../../ui/gitBadge";
import { AgentGlyph, type AgentGlyphIcon } from "../../ui/AgentGlyph";
import { MinimizedDetailsTooltip } from "./MinimizedDetailsTooltip";
import { useScrollExit } from "../../ui/tooltip/useScrollExit";

export const MINIMIZED_TOOLTIP_DELAY_MS = 600;

interface MinimizedItemProps {
  /** The pane this stand-in fronts — the key its live activity is read by. */
  paneId: string;
  title: string;
  /** The agent's brand mark; absent/null draws the neutral fallback. */
  icon?: AgentGlyphIcon | null;
  /** The agent's own words for its failure codes, from the catalog. */
  failureLabels?: Readonly<Record<string, string>>;
  /** The agent's live branch badge, when its cwd is a known git HEAD. */
  gitBadge?: GitBadge | null;
  /** The pane's place on a team, when it is on one — shown in the hover
   * details; the compact chip itself carries no team badge. */
  team?: { name: string; role: string } | null;
  /** How the pane was launched and asked to run — the header chip's warning
   * must survive minimizing, so the stand-in carries a bolt marker too,
   * decided the same way ([`usePaneRunsYolo`]). */
  yolo?: PaneYoloStart;
  /** The pane behind this stand-in has no process ([`MinimizedTrayEntry`]). */
  stopped?: boolean;
  /** Accessible action label for the whole control, e.g. "Show Claude 1". */
  label: string;
  /** False while the source workspace is mounted but inactive. */
  active: boolean;
  /** Stable focus target when one stand-in is replaced by another. */
  restorePaneId?: string;
  onClick(event: MouseEvent<HTMLButtonElement>): void;
  /** The pointer came onto the chip (`true`) or left it (`false`) — told
   * only of a chip whose workspace is on screen. */
  onHover?(on: boolean): void;
}

interface MinimizedItemContentProps {
  title: string;
  /** The agent's brand mark; absent/null draws the neutral fallback. */
  icon?: AgentGlyphIcon | null;
  /** The words, when it needs a person — settled by trayChipStatus. The
   * state's hue is the chip's frame; the branch is the hover details' to
   * say; the chip keeps to who and how. */
  status: TrayChipStatus | null;
  yolo?: boolean;
}

/** Shared visual payload for the live control and the tray's hidden sizer. */
export function MinimizedItemContent({
  title,
  icon,
  status,
  yolo,
}: MinimizedItemContentProps) {
  return (
    <>
      <span className="minimized__agent" aria-hidden>
        <AgentGlyph icon={icon} />
      </span>
      <span className="minimized__title">{title}</span>
      {status?.word && (
        <span className={`minimized__word minimized__word--${status.tone}`}>{status.word}</span>
      )}
      {yolo && (
        <YoloBadge size="sm" decorative className="minimized__yolo" />
      )}
    </>
  );
}

/** The sizer's copy of one chip: the same content, reading the same live
 * activity, so a chip that grows a "needs you" is measured with it. */
export function MinimizedItemMeasure({
  paneId,
  title,
  icon,
  yolo,
}: {
  paneId: string;
  title: string;
  icon?: AgentGlyphIcon | null;
  yolo?: PaneYoloStart;
}) {
  const activity = usePaneActivity(paneId);
  const runsYolo = usePaneRunsYolo(paneId, yolo ?? NOT_ASKED_YOLO);
  return (
    <span className="minimized minimized--chip minimized--measure">
      <MinimizedItemContent
        title={title}
        icon={icon}
        status={trayChipStatus(activity)}
        yolo={runsYolo}
      />
    </span>
  );
}

/**
 * The stand-in an agent off the grid shows below it — a compact chip in the
 * tray, whose click shows the agent. It carries no terminal; the real pane is
 * hidden but still mounted in the grid, so showing it is instant (no
 * re-attach, no scrollback replay).
 */
export function MinimizedItem({
  paneId,
  title,
  icon,
  failureLabels,
  gitBadge,
  team,
  yolo,
  stopped,
  label,
  active,
  restorePaneId,
  onClick,
  onHover,
}: MinimizedItemProps) {
  // The stand-in wears the pane's status frame — attention must survive
  // minimizing, and working/done stay worth a chip (`trayChipFrame`).
  const activity = usePaneActivity(paneId);
  const runsYolo = usePaneRunsYolo(paneId, yolo ?? NOT_ASKED_YOLO);
  const frame = trayChipFrame(activity, Boolean(stopped));
  // The hover details spell out what the frame only colours: the same
  // settled badge the pane header renders (domain formats, views render).
  const activityView = activity ? activityBadge(activity, failureLabels) : null;
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const hoverTimer = useRef<number | null>(null);
  const focused = useRef(false);
  const [tooltipAnchor, setTooltipAnchor] = useState<HTMLElement | null>(null);
  /** The cursor is on the chip: its details are pending or up. */
  const [hovered, setHovered] = useState(false);
  const tooltipId = useId();

  const cancelHover = useCallback(() => {
    if (hoverTimer.current === null) return;
    window.clearTimeout(hoverTimer.current);
    hoverTimer.current = null;
  }, []);
  const closeTooltip = useCallback(() => {
    cancelHover();
    setTooltipAnchor(null);
  }, [cancelHover]);
  const openTooltip = () => {
    cancelHover();
    setTooltipAnchor(buttonRef.current);
  };
  // Read at the moment it is told, so the leave below stays one callback.
  const hover = useRef(onHover);
  hover.current = onHover;
  /** The pointer is on the chip, as `onHover` was told. */
  const pointerOn = useRef(false);
  // The cursor leaving — off the chip, or the overflow list scrolled out
  // from under it (useScrollExit): the cursor's details go; focus keeps its.
  const pointerLeft = useCallback(() => {
    cancelHover();
    setHovered(false);
    pointerOn.current = false;
    hover.current?.(false);
    if (!focused.current) setTooltipAnchor(null);
  }, [cancelHover]);
  useScrollExit(hovered, buttonRef, pointerLeft);
  useEffect(() => cancelHover, [cancelHover]);
  // A chip that goes from under the pointer with no leave to hear — its
  // popover closed, it moved into the overflow, its workspace off screen —
  // tells the pointer gone all the same: what it was told on would stand.
  useEffect(
    () => () => {
      if (pointerOn.current) hover.current?.(false);
    },
    [],
  );
  useEffect(() => {
    if (active) return;
    closeTooltip();
    if (pointerOn.current) pointerLeft();
  }, [active, closeTooltip, pointerLeft]);

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        className={`minimized minimized--chip${frame === "none" ? "" : ` minimized--frame-${frame}`}`}
        onMouseEnter={() => {
          if (!active) return;
          setHovered(true);
          pointerOn.current = true;
          onHover?.(true);
          cancelHover();
          hoverTimer.current = window.setTimeout(
            openTooltip,
            MINIMIZED_TOOLTIP_DELAY_MS,
          );
        }}
        onMouseLeave={pointerLeft}
        onFocus={() => {
          focused.current = true;
          if (active) openTooltip();
        }}
        onBlur={() => {
          focused.current = false;
          closeTooltip();
        }}
        onClick={(event) => {
          closeTooltip();
          onClick(event);
        }}
        data-restore-pane-id={restorePaneId}
        aria-label={label}
        aria-describedby={active && tooltipAnchor ? tooltipId : undefined}
      >
        <MinimizedItemContent
          title={title}
          icon={icon}
          status={trayChipStatus(activity)}
          yolo={runsYolo}
        />
      </button>
      {active && tooltipAnchor && (
        <MinimizedDetailsTooltip
          anchor={tooltipAnchor}
          id={tooltipId}
          title={title}
          activity={activityView}
          gitBadge={gitBadge}
          team={team}
          stopped={stopped}
        />
      )}
    </>
  );
}
