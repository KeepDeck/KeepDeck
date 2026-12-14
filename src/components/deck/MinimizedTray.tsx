import {
  Fragment,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import type { GitBadge } from "../../ui/gitBadge";
import type { AgentGlyphIcon } from "../../ui/AgentGlyph";
import type { PaneYoloStart } from "../../presentation/paneYolo";
import { TRAY_LABELS, trayLabel, type TrayRun } from "../../presentation/trayView";
import { MinimizedItem, MinimizedItemMeasure } from "./MinimizedItem";
import { isBehindModalLayer } from "../../ui/inertBackground";

export const MINIMIZED_TRAY_ITEM_MAX_WIDTH = 272;
export const MINIMIZED_TRAY_GAP = 8;
export const MINIMIZED_TRAY_OVERFLOW_WIDTH = 48;

const POPOVER_GAP = 6;
const POPOVER_MARGIN = 8;
const POPOVER_MAX_HEIGHT = 320;
const POPOVER_MIN_WIDTH = 160;

export interface MinimizedTrayEntry {
  id: string;
  title: string;
  /** The agent's brand mark; absent/null draws the neutral fallback. */
  icon?: AgentGlyphIcon | null;
  /** The agent's own words for its failure codes, from the catalog. */
  failureLabels?: Readonly<Record<string, string>>;
  gitBadge?: GitBadge | null;
  /** The pane's place on a team, when it is on one — the hover details name
   * the team and role, since the chip itself is too small for the badge. */
  team?: { name: string; role: string } | null;
  /** How the pane was launched and asked to run — with the agent's own word,
   * what decides the chip's bolt marker. */
  yolo?: PaneYoloStart;
  /** The pane is stopped (suspended, or parked at launch). Without this the
   * chip claims a running agent that isn't there — the pane is minimized AND
   * has no process, and only the chip is on screen to say so. */
  stopped?: boolean;
  label: string;
  /** Why it is on the shelf, in words, and whether it begins a run of chips
   * on the shelf for one reason (`trayRuns`). */
  run: TrayRun;
  /** Show the agent: the chip's one act. */
  onShow(): void;
  /** The pointer came onto the chip, or left it: what the show would make
   * of the stage is drawn meanwhile. */
  onHover(on: boolean): void;
}

/** How many direct items fit while reserving a final +N control — an item
 * being a chip with the words of its run, when it begins one. */
export function visibleTrayItemCount(
  availableWidth: number,
  naturalWidths: readonly number[],
): number {
  const widths = naturalWidths.map((width) =>
    Math.max(0, Math.min(MINIMIZED_TRAY_ITEM_MAX_WIDTH, width)),
  );
  if (widths.length === 0) return 0;
  const allItemsWidth =
    widths.reduce((sum, width) => sum + width, 0) +
    Math.max(0, widths.length - 1) * MINIMIZED_TRAY_GAP;
  if (allItemsWidth <= availableWidth) return widths.length;

  // The overflow control sits after the visible items, so every direct item
  // also needs the gap that separates it from its following sibling.
  let used = MINIMIZED_TRAY_OVERFLOW_WIDTH;
  let visible = 0;
  for (const width of widths) {
    const next = used + MINIMIZED_TRAY_GAP + width;
    if (next > availableWidth) break;
    used = next;
    visible += 1;
  }
  return Math.min(widths.length - 1, visible);
}

function sameWidths(left: readonly number[], right: readonly number[]) {
  return (
    left.length === right.length &&
    left.every((width, index) => width === right[index])
  );
}

interface PopoverPosition {
  top: number;
  left: number;
  maxHeight: number;
}

function popoverPosition(
  anchor: DOMRect,
  contentHeight: number,
  viewportWidth: number,
  viewportHeight: number,
  popoverWidth: number,
): PopoverPosition {
  const availableAbove = Math.max(
    0,
    anchor.top - POPOVER_MARGIN - POPOVER_GAP,
  );
  const availableBelow = Math.max(
    0,
    viewportHeight - POPOVER_MARGIN - anchor.bottom - POPOVER_GAP,
  );
  const above = availableAbove >= availableBelow;
  const maxHeight = Math.min(
    POPOVER_MAX_HEIGHT,
    above ? availableAbove : availableBelow,
  );
  const renderedHeight = Math.min(contentHeight, maxHeight);
  const left = Math.max(
    POPOVER_MARGIN,
    Math.min(
      anchor.right - popoverWidth,
      viewportWidth - popoverWidth - POPOVER_MARGIN,
    ),
  );

  return {
    top: above
      ? anchor.top - POPOVER_GAP - renderedHeight
      : anchor.bottom + POPOVER_GAP,
    left,
    maxHeight,
  };
}

/** A chip in the row, and the reason it begins a run with, when it does —
 * one slot, measured and drawn as one. */
function TraySlot({ reason, children }: { reason: string | null; children: ReactNode }) {
  return (
    <span className="deck__tray-slot">
      {reason !== null && <span className="deck__tray-reason">{reason}</span>}
      {children}
    </span>
  );
}

function focusAfterRestore(anchor: HTMLButtonElement, paneId: string) {
  const ownerDocument = anchor.ownerDocument;
  const focusTarget = () => {
    // Do not steal focus if the user moved it elsewhere before this frame.
    const current = ownerDocument.activeElement;
    if (current && current !== ownerDocument.body && current.isConnected) {
      return;
    }
    if (anchor.isConnected) {
      anchor.focus({ preventScroll: true });
      return;
    }
    const replacement = Array.from(
      ownerDocument.querySelectorAll<HTMLElement>("[data-restore-pane-id]"),
    ).find(
      (candidate) => candidate.dataset.restorePaneId === paneId,
    );
    if (replacement) {
      replacement.focus({ preventScroll: true });
      if (ownerDocument.activeElement === replacement) return;
    }
    const pane = Array.from(
      ownerDocument.querySelectorAll<HTMLElement>("[data-pane-id]"),
    ).find((candidate) => candidate.dataset.paneId === paneId);
    pane?.focus({ preventScroll: true });
  };

  const view = ownerDocument.defaultView;
  if (view) {
    view.requestAnimationFrame(focusTarget);
  } else {
    focusTarget();
  }
}

function MinimizedOverflow({
  anchor,
  id,
  entries,
  from,
  popoverWidth,
  onClose,
}: {
  anchor: HTMLButtonElement;
  id: string;
  /** Every chip of the shelf; the overflow draws those from `from` on. */
  entries: MinimizedTrayEntry[];
  /** The first chip the row did not draw. */
  from: number;
  popoverWidth: number;
  onClose(): void;
}) {
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const [position, setPosition] = useState<PopoverPosition | null>(null);
  const hidden = entries.slice(from);
  const runs = runsOf(entries);

  const recompute = useCallback(() => {
    const popover = popoverRef.current;
    if (!popover) return;
    const viewportWidth =
      document.documentElement.clientWidth || window.innerWidth;
    const viewportHeight =
      document.documentElement.clientHeight || window.innerHeight;
    setPosition(
      popoverPosition(
        anchor.getBoundingClientRect(),
        Math.max(popover.scrollHeight, popover.getBoundingClientRect().height),
        viewportWidth,
        viewportHeight,
        popoverWidth,
      ),
    );
  }, [anchor, popoverWidth]);

  useLayoutEffect(() => {
    recompute();
    window.addEventListener("scroll", recompute, true);
    window.addEventListener("resize", recompute);
    return () => {
      window.removeEventListener("scroll", recompute, true);
      window.removeEventListener("resize", recompute);
    };
  }, [recompute]);

  useLayoutEffect(() => {
    popoverRef.current?.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    // Both paths yield to a dialog stacked over the popover. They are
    // capture-phase, so without the check Escape dismissed the popover first
    // and then handed focus to an anchor the layer had already made
    // unfocusable — silently dropping the keyboard — and a click on the
    // backdrop closed a popover the user never touched. We are still here
    // when the dialog goes.
    const onPointerDown = (event: PointerEvent) => {
      if (isBehindModalLayer(popoverRef.current)) return;
      const target = event.target instanceof Node ? event.target : null;
      if (
        anchor.contains(target) ||
        popoverRef.current?.contains(target)
      ) {
        return;
      }
      onClose();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (isBehindModalLayer(popoverRef.current)) return;
      onClose();
      anchor.focus();
    };
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [anchor, onClose]);

  return createPortal(
    <div
      ref={popoverRef}
      id={id}
      role="dialog"
      aria-modal={false}
      aria-label={TRAY_LABELS.overflow}
      tabIndex={-1}
      className="minimized-overflow"
      style={{
        width: popoverWidth,
        top: position?.top ?? 0,
        left: position?.left ?? 0,
        maxHeight: position?.maxHeight ?? POPOVER_MAX_HEIGHT,
        visibility: position ? "visible" : "hidden",
      }}
    >
      <div className="minimized-overflow__header">
        <span>{TRAY_LABELS.overflow}</span>
        <span>{hidden.length}</span>
      </div>
      <div className="minimized-overflow__list">
        {hidden.map((entry, at) => {
          // Its first chip says the reason of a run the row began.
          const reason = trayLabel(runs, from + at, from);
          return (
            <Fragment key={entry.id}>
              {reason !== null && <span className="deck__tray-reason">{reason}</span>}
              <MinimizedItem
                paneId={entry.id}
                title={entry.title}
                icon={entry.icon}
                failureLabels={entry.failureLabels}
                gitBadge={entry.gitBadge}
                team={entry.team}
                yolo={entry.yolo}
                stopped={entry.stopped}
                label={entry.label}
                active
                restorePaneId={entry.id}
                onHover={entry.onHover}
                onClick={() => {
                  onClose();
                  entry.onShow();
                  // Wait for the show's commit: the overflow trigger may
                  // remain, or it may disappear when the final hidden pane
                  // returns.
                  focusAfterRestore(anchor, entry.id);
                }}
              />
            </Fragment>
          );
        })}
      </div>
    </div>,
    anchor.ownerDocument.body,
  );
}

/** The runs of the chips, as their entries carry them. */
const runsOf = (entries: readonly MinimizedTrayEntry[]) => entries.map((entry) => entry.run);

/**
 * One fixed-height shelf of the agents off the grid, in the order it is
 * given, each run of one reason said once, before its first chip. If they
 * do not all fit, the last slot becomes an explicit +N control whose
 * popover exposes exactly the overflowed remainder without growing the deck
 * — its first chip saying the reason of a run the row began.
 */
export function MinimizedTray({
  entries,
  active,
}: {
  entries: MinimizedTrayEntry[];
  active: boolean;
}) {
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const sizerRef = useRef<HTMLDivElement | null>(null);
  const overflowRef = useRef<HTMLButtonElement | null>(null);
  const [availableWidth, setAvailableWidth] = useState<number | null>(null);
  const [itemWidths, setItemWidths] = useState<number[]>([]);
  const [overflowOpen, setOverflowOpen] = useState(false);
  const popoverId = useId();

  useLayoutEffect(() => {
    const viewport = viewportRef.current;
    const sizer = sizerRef.current;
    if (!viewport || !sizer) return;
    const measure = () => {
      setAvailableWidth(viewport.getBoundingClientRect().width);
      const measured = Array.from(sizer.children).map((child) => {
        const width = child.getBoundingClientRect().width;
        return width > 0
          ? Math.min(MINIMIZED_TRAY_ITEM_MAX_WIDTH, width)
          : MINIMIZED_TRAY_ITEM_MAX_WIDTH;
      });
      setItemWidths((current) =>
        sameWidths(current, measured) ? current : measured,
      );
    };
    measure();
    const observer = window.ResizeObserver
      ? new window.ResizeObserver(measure)
      : null;
    observer?.observe(viewport);
    observer?.observe(sizer);
    // Each chip too: a chip's width follows its agent's live status (the
    // word "needs you" comes and goes), and a chip narrower than the widest
    // changes size without the sizer's own box moving.
    for (const child of Array.from(sizer.children)) observer?.observe(child);
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [entries]);

  const resolvedWidths =
    itemWidths.length === entries.length
      ? itemWidths
      : entries.map(() => MINIMIZED_TRAY_ITEM_MAX_WIDTH);

  const visibleCount =
    availableWidth === null
      ? entries.length
      : visibleTrayItemCount(availableWidth, resolvedWidths);
  const visibleEntries = entries.slice(0, visibleCount);
  const runs = runsOf(entries);
  const hiddenCount = entries.length - visibleCount;
  const hiddenWidths = resolvedWidths.slice(visibleCount);
  const popoverWidth = Math.max(
    POPOVER_MIN_WIDTH,
    Math.max(0, ...hiddenWidths) + 16,
  );
  const closeOverflow = useCallback(() => setOverflowOpen(false), []);

  useEffect(() => {
    if (hiddenCount === 0) setOverflowOpen(false);
  }, [hiddenCount]);
  useEffect(() => {
    if (!active) setOverflowOpen(false);
  }, [active]);

  return (
    <div className="deck__tray">
      <div ref={sizerRef} className="deck__tray-sizer" aria-hidden>
        {entries.map((entry, i) => (
          <TraySlot key={entry.id} reason={trayLabel(runs, i, 0)}>
            <MinimizedItemMeasure
              paneId={entry.id}
              title={entry.title}
              icon={entry.icon}
              yolo={entry.yolo}
            />
          </TraySlot>
        ))}
      </div>
      <div ref={viewportRef} className="deck__tray-items">
        {visibleEntries.map((entry, i) => (
          <TraySlot key={entry.id} reason={trayLabel(runs, i, 0)}>
            <MinimizedItem
              paneId={entry.id}
              title={entry.title}
              icon={entry.icon}
              failureLabels={entry.failureLabels}
              gitBadge={entry.gitBadge}
              team={entry.team}
              yolo={entry.yolo}
              stopped={entry.stopped}
              label={entry.label}
              active={active}
              restorePaneId={entry.id}
              onHover={entry.onHover}
              onClick={(event) => {
                entry.onShow();
                focusAfterRestore(event.currentTarget, entry.id);
              }}
            />
          </TraySlot>
        ))}
        {hiddenCount > 0 && (
          <button
            ref={overflowRef}
            type="button"
            className="minimized-overflow__trigger"
            aria-label={TRAY_LABELS.more(hiddenCount)}
            aria-haspopup="dialog"
            aria-expanded={active && overflowOpen}
            aria-controls={active && overflowOpen ? popoverId : undefined}
            onClick={() => {
              if (active) setOverflowOpen((open) => !open);
            }}
          >
            +{hiddenCount}
          </button>
        )}
      </div>
      {active && overflowOpen && overflowRef.current && hiddenCount > 0 && (
        <MinimizedOverflow
          anchor={overflowRef.current}
          id={popoverId}
          entries={entries}
          from={visibleCount}
          popoverWidth={popoverWidth}
          onClose={closeOverflow}
        />
      )}
    </div>
  );
}
