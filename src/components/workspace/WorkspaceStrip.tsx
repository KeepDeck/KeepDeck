import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ArchiveIcon, PlusIcon } from "@keepdeck/ui-kit/icons";
import { DisclosureChevron } from "@keepdeck/ui-kit/DisclosureChevron";
import { collectMarkRects, markGroups } from "../../ui/stripDnd";
import {
  animateElementReorder,
  animateFixedElementToRect,
  snapshotElementRects,
  usePointerDrag,
  type ElementRectSnapshot,
} from "../../ui/dragManager";
import { dropPlace, markAtY, type WorkspacePlace } from "../../domain/deck";
import { STRIP_WORDS, type StripView, type WorkspaceMark } from "../../presentation/stripView";
import { stripGroupView } from "../../presentation/stripExpand";
import { useEdgeReveal } from "../useEdgeReveal";
import { stripTeamsId, useStripTeams } from "./useStripTeams";
import { STRIP_MOTION_MS } from "../../ui/stripTeamsMotion";
import { useKeepActiveInView } from "./useKeepActiveInView";
import { ContextMenu } from "../../ui/contextMenu";
import { WORKSPACE_WORDS, workspaceMenuView } from "../../presentation/workspaceCrumbView";
import { workspaceMenuActions } from "./workspaceMenuActions";

interface WorkspaceStripProps {
  view: StripView;
  workspacesOpen: boolean;
  onSelect(id: string): void;
  /** Open team `teamId` of workspace `wsId` — a team row of the slid-open
   * strip. */
  onEnterTeam(wsId: string, teamId: string): void;
  onAdd(): void;
  /** Move workspace `id` to `place` (long-press drag reorder, or a mark's
   * menu). */
  onReorder(id: string, place: WorkspacePlace): void;
  /** What a mark's right-click menu does — the crumb's acts, for the
   * workspace whose mark it is. */
  markActs: {
    rename(wsId: string): void;
    settings(wsId: string): boolean;
    archive(wsId: string): void;
    close(wsId: string): void;
  };
  /** Open the Workspaces window on the archived workspaces — the door at
   * the strip's foot, there while any is archived. */
  onOpenArchived(): void;
  /** The running build, or null until `app_info` answers. At the strip's
   * foot: read a few times a year, when a report needs writing — on screen,
   * and out of the way. */
  version: string | null;
}

/** Hold this long before a press turns into a reorder drag (vs. a select click). */
const LONG_PRESS_MS = 300;
/** Moving more than this before the hold arms cancels it — it wasn't a hold. */
const MOVE_CANCEL_PX = 10;
/** The reorder's motion runs on the strip's one clock. */
const REORDER_ANIMATION_MS = STRIP_MOTION_MS;

interface DragSource {
  mark: WorkspaceMark;
  grabOffsetY: number;
  rect: { left: number; top: number; width: number; height: number };
}

/** Snapshot of the mark being dragged, used to render the floating ghost. */
interface DragGhost {
  mark: WorkspaceMark;
  /** The strip was open when the drag began: the ghost carries the name
   * too, as the row did — the name leaves the column with its mark. */
  named: boolean;
  left: number;
  width: number;
  height: number;
  top: number;
}

/**
 * The left strip: a column of workspace marks — «+» and settings pinned on top, the
 * marks under it (press-and-hold one to drag it to a new place), the build
 * at the foot. Resting the pointer on it opens it over the stage — the
 * stage does not move (`useEdgeReveal`) — as the team switcher: each
 * workspace's full name beside its mark, and the teams of every workspace
 * whose list is open under it (`useStripTeams`). A mark goes to its
 * workspace (the team it last had open, or its cards screen); a chevron
 * opens or folds its own list; a team row goes to that team. A drag holds
 * the strip as it is, folding only the dragged workspace's own list. The
 * cards screen stays the keyboard's way to a team.
 */
export function WorkspaceStrip({
  view,
  workspacesOpen,
  onSelect,
  onEnterTeam,
  onAdd,
  onReorder,
  markActs,
  onOpenArchived,
  version,
}: WorkspaceStripProps) {
  const [ghost, setGhost] = useState<DragGhost | null>(null);
  /** The mark whose right-click menu is open, and where the pointer was. */
  const [markMenu, setMarkMenu] = useState<{ mark: WorkspaceMark; at: { x: number; y: number } } | null>(null);
  const colRef = useRef<HTMLDivElement>(null);
  const reveal = useEdgeReveal(colRef, ghost !== null);
  const { active } = view;
  const settingsOpener = useRef<HTMLButtonElement | null>(null);

  // The button is keyed to the page that opened the dialog. Navigation
  // disconnects it, and a pane or another dialog may already own focus.
  useEffect(() => {
    if (workspacesOpen) return;
    const opener = settingsOpener.current;
    settingsOpener.current = null;
    if (opener?.isConnected && document.activeElement === document.body) {
      opener.focus({ preventScroll: true });
    }
  }, [workspacesOpen]);

  const listRef = useRef<HTMLUListElement>(null);
  const teams = useStripTeams(reveal.open, ghost?.mark.id ?? null, view, listRef);
  useKeepActiveInView(
    listRef,
    active?.id ?? null,
    !reveal.open && ghost === null,
  );
  const ghostRef = useRef<HTMLDivElement>(null);
  const flipBefore = useRef<ElementRectSnapshot | null>(null);
  const cancelSettle = useRef<(() => void) | null>(null);

  // Position the ghost once when a drag begins; thereafter pointermove moves
  // it directly via the ref, so list re-renders from reordering never reset it.
  useLayoutEffect(() => {
    if (ghost && ghostRef.current) ghostRef.current.style.top = `${ghost.top}px`;
  }, [ghost]);

  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list || !flipBefore.current) return;
    const before = flipBefore.current;
    flipBefore.current = null;
    animateElementReorder(markGroups(list), markId, before, {
      durationMs: REORDER_ANIMATION_MS,
    });
  }, [view.marks]);

  useEffect(
    () => () => {
      cancelSettle.current?.();
      cancelSettle.current = null;
    },
    [],
  );

  const settleGhost = (id: string) => {
    const ghostEl = ghostRef.current;
    const slot = markGroups(listRef.current).find((el) => markId(el) === id);
    if (!ghostEl || !slot) {
      setGhost(null);
      return;
    }
    // The ghost is the mark's image: it lands on the mark, not on the whole
    // group (a group with its teams listed is taller than its mark).
    const rect = markLayoutRect(listRef.current, slot);
    const markButton = slot.querySelector<HTMLElement>(".strip__mark");
    if (markButton) {
      rect.top += markButton.offsetTop;
      rect.height = markButton.offsetHeight;
      rect.width = markButton.offsetWidth;
    }
    cancelSettle.current = animateFixedElementToRect(ghostEl, rect, {
      durationMs: REORDER_ANIMATION_MS,
      opacity: 0.65,
      transform: "scale(1)",
      onDone: () => {
        cancelSettle.current = null;
        setGhost(null);
      },
    });
  };

  const drag = usePointerDrag<DragSource>({
    holdMs: LONG_PRESS_MS,
    cancelBeforeStartPx: MOVE_CANCEL_PX,
    onStart: ({ source }) => {
      cancelSettle.current?.();
      cancelSettle.current = null;
      setGhost({ mark: source.mark, named: reveal.open, ...source.rect });
    },
    onMove: ({ source, current }) => {
      if (ghostRef.current) {
        ghostRef.current.style.top = `${current.y - source.grabOffsetY}px`;
      }
      const list = listRef.current;
      if (!list) return;
      const rects = collectMarkRects(list);
      const overId = markAtY(current.y, rects);
      const place = overId && dropPlace(rects.map((r) => r.id), source.mark.id, overId);
      if (!place) return;
      flipBefore.current = snapshotElementRects(markGroups(list), markId);
      onReorder(source.mark.id, place);
    },
    onDrop: ({ source }) => settleGhost(source.mark.id),
    onCancel: () => setGhost(null),
  });

  const onMarkPointerDown = (e: React.PointerEvent<HTMLButtonElement>, mark: WorkspaceMark) => {
    if (e.button !== 0) return;
    const r = e.currentTarget.getBoundingClientRect();
    drag.startPointerDrag(e.nativeEvent, {
      mark,
      grabOffsetY: e.clientY - r.top,
      rect: { left: r.left, top: r.top, width: r.width, height: r.height },
    });
  };

  return (
    <nav
      className={`strip${reveal.open ? " strip--revealed" : ""}`}
      aria-label={STRIP_WORDS.nav}
    >
      <div className="strip__col" ref={colRef}>
        <button
          type="button"
          className="strip__mark strip__mark--add"
          onClick={onAdd}
          aria-label={STRIP_WORDS.addWorkspace}
          title={STRIP_WORDS.addWorkspace}
        >
          <span className="strip__tile" aria-hidden>
            <PlusIcon />
          </span>
          <span className="strip__name" aria-hidden>
            {STRIP_WORDS.addWorkspace}
          </span>
        </button>
        {active && (
          <button
            key={JSON.stringify([active.id, active.teamOpen])}
            type="button"
            className="strip__mark strip__mark--settings"
            aria-haspopup="dialog"
            aria-label={STRIP_WORDS.projectSettingsLabel(active.name)}
            title={STRIP_WORDS.projectSettingsTitle(active.name)}
            onClick={(event) => {
              if (markActs.settings(active.id)) settingsOpener.current = event.currentTarget;
            }}
          >
            <span className="strip__tile" aria-hidden>
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
                <path d="M3 19V5a1 1 0 0 1 1-1h5l2 3h8a2 2 0 0 1 2 2v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z" />
                <path d="M7 11h10M7 16h10M10 9.5v3M14 14.5v3" />
              </svg>
            </span>
            <span className="strip__name" aria-hidden>
              {STRIP_WORDS.projectSettings}
              <small>{active.name}</small>
            </span>
          </button>
        )}
        <ul
          ref={listRef}
          className={`strip__marks${ghost ? " strip__marks--reordering" : ""}`}
        >
          {view.marks.map((mark) => {
            const group = stripGroupView(
              mark,
              { expanded: teams.isExpanded(mark.id), drawn: teams.isDrawn(mark.id) },
              { open: reveal.open, draggedId: ghost?.mark.id ?? null },
            );
            const toggle = group.toggle;
            const listId = stripTeamsId(mark.id);
            return (
              // The GROUP is the reorder's item (data-ws-id), unpositioned
              // so the list stays the offsetParent the hit-test measures
              // through — and a reorder carries the teams with their mark.
              <li
                key={mark.id}
                data-ws-id={mark.id}
                className={`strip__group${group.placeholder ? " strip__group--placeholder" : ""}`}
              >
                <div className="strip__head">
                  <button
                    type="button"
                    className={`strip__mark${mark.active ? " strip__mark--active" : ""}`}
                    onClick={() => onSelect(mark.id)}
                    onPointerDown={(e) => onMarkPointerDown(e, mark)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      setMarkMenu({ mark, at: { x: e.clientX, y: e.clientY } });
                    }}
                    aria-current={mark.active || undefined}
                    aria-label={mark.label}
                    title={mark.label}
                  >
                    <MarkFace mark={mark} />
                    <span className="strip__name" aria-hidden>
                      {mark.name}
                    </span>
                  </button>
                  {toggle && (
                    <button
                      type="button"
                      className="strip__toggle"
                      onClick={() => teams.toggle(mark.id)}
                      aria-label={toggle.label}
                      title={toggle.label}
                      aria-expanded={toggle.expanded}
                      aria-controls={toggle.expanded ? listId : undefined}
                      inert={!toggle.reachable}
                    >
                      {toggle.count !== null && (
                        <span className="strip__count">{toggle.count}</span>
                      )}
                      <DisclosureChevron open={toggle.expanded} />
                    </button>
                  )}
                </div>
                {group.listDrawn && (
                  // Rendered only while listed: a shut strip holds no
                  // hidden rows to tab into.
                  <ul id={listId} className="strip__teams" aria-label={mark.name}>
                    {mark.teams.map((team) => (
                      <li key={team.id}>
                        <button
                          type="button"
                          className={`strip__team${team.open ? " strip__team--open" : ""}`}
                          onClick={() => onEnterTeam(mark.id, team.id)}
                          aria-current={team.open || undefined}
                          aria-label={team.label}
                          title={team.label}
                        >
                          <span className={`team-dot team-dot--${team.dot}`} aria-hidden />
                          <span className="strip__team-name">{team.name}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            );
          })}
        </ul>
        {view.archivedDoor && (
          <button
            type="button"
            className="strip__mark strip__mark--archive"
            onClick={onOpenArchived}
            aria-label={view.archivedDoor.label}
            title={view.archivedDoor.label}
          >
            <span className="strip__tile" aria-hidden>
              <ArchiveIcon />
              <span className="kd-count-badge strip__badge">{view.archivedDoor.count}</span>
            </span>
            <span className="strip__name" aria-hidden>
              {STRIP_WORDS.archivedDoor}
            </span>
          </button>
        )}
        {version !== null && (
          <footer className="strip__foot" title={STRIP_WORDS.build(version)}>
            {version}
          </footer>
        )}
      </div>

      {markMenu && (
        <ContextMenu
          at={markMenu.at}
          ariaLabel={WORKSPACE_WORDS.markMenu(markMenu.mark.name)}
          actions={workspaceMenuActions(workspaceMenuView(markMenu.mark, "mark"), {
            rename: () => markActs.rename(markMenu.mark.id),
            move: (place) => onReorder(markMenu.mark.id, place),
            settings: () => markActs.settings(markMenu.mark.id),
            archive: () => markActs.archive(markMenu.mark.id),
            close: () => markActs.close(markMenu.mark.id),
          })}
          onClose={() => setMarkMenu(null)}
        />
      )}

      {ghost &&
        createPortal(
          <div
            ref={ghostRef}
            className="strip__ghost"
            style={{ left: ghost.left, width: ghost.width, height: ghost.height }}
          >
            <MarkFace mark={ghost.mark} />
            {ghost.named && (
              <span className="strip__name" aria-hidden>
                {ghost.mark.name}
              </span>
            )}
          </div>,
          document.body,
        )}
    </nav>
  );
}

/** A mark's face — the tile with its letters and dot. No name under it: at
 * the strip's width a name only fits as an ellipsis; the full one shows
 * beside the mark while the strip is open, and in the bar's first crumb.
 * The mark and its drag ghost share it: the ghost is the mark's image. */
function MarkFace({ mark }: { mark: WorkspaceMark }) {
  return (
    <>
      <span className="strip__tile" aria-hidden>
        {mark.initials}
        {mark.dot && <span className={`strip__dot strip__dot--${mark.dot}`} />}
      </span>
    </>
  );
}


function markId(element: HTMLElement): string {
  return element.dataset.wsId ?? "";
}

/** Where the dropped ghost settles: the mark's layout box, measured through
 * the list (its only positioned ancestor), untouched by FLIP transforms. */
function markLayoutRect(list: HTMLElement | null, mark: HTMLElement) {
  const listRect = list?.getBoundingClientRect();
  return {
    left: (listRect?.left ?? 0) + mark.offsetLeft - (list?.scrollLeft ?? 0),
    top: (listRect?.top ?? 0) + mark.offsetTop - (list?.scrollTop ?? 0),
    width: mark.offsetWidth,
    height: mark.offsetHeight,
  };
}
