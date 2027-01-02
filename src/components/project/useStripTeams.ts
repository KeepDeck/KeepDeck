import { useEffect, useLayoutEffect, useReducer, useRef, type RefObject } from "react";
import {
  NOTHING_LISTED,
  expandTeams,
  listChanges,
  planListMotions,
} from "../../presentation/stripExpand";
import type { StripView } from "../../presentation/stripView";
import { browserClock, reducedMotion } from "@keepdeck/ui-kit/tween";
import { STRIP_MOTION_MS, animateTeamList, type MotionHandle } from "../../ui/stripTeamsMotion";

/** The id a project's team list carries — what the chevron controls and
 * what the motion finds. */
export const stripTeamsId = (projectId: string) => `strip-teams-${projectId}`;

/**
 * The slid-open strip's team lists: which are listed (`expandTeams`
 * decides) and how they move. Opening lists the active project's teams
 * and the ones kept open last time; a chevron opens or folds any list;
 * shutting folds them away with the strip. A drag holds the strip as it
 * is — except the dragged project's own list, which folds out of the way
 * and reopens where it lands.
 *
 * Every list motion runs height and scroll on one curve
 * (`animateTeamList`), to the numbers `stripExpand` computes — the row a
 * list hangs from never moves on its own, and only one motion at a time
 * drives the scroll.
 */
export function useStripTeams(
  open: boolean,
  /** The project a drag holds, or null: its own list folds out of the
   * way, and reopens where it lands. */
  dragged: string | null,
  view: StripView,
  listRef: RefObject<HTMLElement | null>,
) {
  const [state, dispatch] = useReducer(expandTeams, NOTHING_LISTED);
  const active = view.marks.find((mark) => mark.active);

  // The view the first-open decision reads, through a ref: only opening or
  // shutting the strip re-decides, while a mark's teams changing under an
  // open strip must not yank a list the person moved elsewhere.
  const viewRef = useRef({ active, view });
  viewRef.current = { active, view };
  // Before paint: the strip's first open frame already holds its list,
  // so the edge and the list start together instead of a frame apart.
  useLayoutEffect(() => {
    const { active, view } = viewRef.current;
    dispatch(
      open
        ? {
            kind: "open",
            activeId: active?.id ?? "",
            listable: view.marks.filter((mark) => mark.teams.length > 0).map((mark) => mark.id),
          }
        : { kind: "close" },
    );
  }, [open]);

  // Before paint, like open and close: the drag's first frame already
  // carries just the mark.
  useLayoutEffect(() => {
    dispatch(dragged !== null ? { kind: "hold", projectId: dragged } : { kind: "release" });
  }, [dragged]);

  const before = useRef(NOTHING_LISTED);
  /** One running motion per list: lists open and fold independently. */
  const motions = useRef(new Map<string, MotionHandle>());

  /** The ONE motion writing the scroll, across every commit: a new
   * scroll-driving motion takes the scroll from it rather than fight it. */
  const scrollOwner = useRef<MotionHandle | null>(null);
  const stopMotion = (id: string) => {
    motions.current.get(id)?.stop();
    motions.current.delete(id);
  };
  const start = (id: string, handle: MotionHandle, drivesScroll: boolean) => {
    motions.current.set(id, handle);
    if (!drivesScroll) return;
    scrollOwner.current?.releaseScroll();
    scrollOwner.current = handle;
  };

  // Measure, plan, run: the plan (which lists move, which ONE carries the
  // scroll) is stripExpand's; this reads the DOM it needs and starts the
  // motions it decided.
  useLayoutEffect(() => {
    const { active, view } = viewRef.current;
    const list = listRef.current;
    const was = before.current;
    before.current = state;
    if (!list) return;
    const block = (id: string) => document.getElementById(stripTeamsId(id));
    const { opened, folding } = listChanges(was, state);
    if (opened.length === 0 && folding.length === 0) return;
    const listBox = list.getBoundingClientRect();
    const elements = new Map<string, HTMLElement>();

    // Two passes for the openers: every one measured at where it starts
    // before any row is read, so all rows come from ONE layout.
    const starts = opened.flatMap((id) => {
      const el = block(id);
      if (!el) return [];
      elements.set(id, el);
      // A list caught mid-fold opens from the height it reached, not from
      // nothing — reopening under the pointer must not snap it shut first.
      const reached = el.style.height === "" ? 0 : parseFloat(el.style.height) || 0;
      el.style.height = "auto";
      const full = el.scrollHeight;
      el.style.height = `${reached}px`;
      return [{ id, reached, full, el }];
    });
    const opening = starts.map(({ el, ...start }) => {
      const head = el.previousElementSibling ?? el;
      const row = head.getBoundingClientRect();
      return { ...start, row: { top: row.top - listBox.top, bottom: row.bottom - listBox.top } };
    });
    const folds = folding.flatMap((id) => {
      const el = block(id);
      if (!el) {
        dispatch({ kind: "settled", projectId: id });
        return [];
      }
      elements.set(id, el);
      return [{ id, height: el.offsetHeight }];
    });

    const plans = planListMotions(
      opening,
      folds,
      active?.id ?? null,
      view.marks.map((mark) => mark.id),
      { scrollTop: list.scrollTop, viewportHeight: list.clientHeight, contentHeight: list.scrollHeight },
    );
    const durationMs = reducedMotion() ? 0 : STRIP_MOTION_MS;
    for (const plan of plans) {
      const el = elements.get(plan.id);
      if (!el) continue; // a plan is made only for a measured block
      const opens = plan.to > 0;
      stopMotion(plan.id);
      start(
        plan.id,
        animateTeamList({ block: el, list, ...plan, durationMs }, browserClock, () => {
          motions.current.delete(plan.id);
          if (opens) {
            // Settled: back to its natural height, so a team added or gone
            // while it is open simply grows or shrinks it.
            el.style.height = "";
          } else {
            dispatch({ kind: "settled", projectId: plan.id });
          }
        }),
        plan.scrollTo !== null,
      );
    }
    // The reducer state is the change being animated; the list ref is stable.
  }, [state, listRef]);

  // A person scrolling takes over: the motion lands at once rather than
  // keep writing a scroll under the wheel.
  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    // The map itself lives for the hook's life; copy its reference for the
    // cleanup so the teardown stops the motions that exist then, not a
    // captured snapshot.
    const running = motions.current;
    const takeOver = () => {
      for (const handle of [...running.values()]) handle.finish();
    };
    list.addEventListener("wheel", takeOver, { passive: true });
    return () => {
      list.removeEventListener("wheel", takeOver);
      for (const handle of running.values()) handle.stop();
    };
  }, [listRef]);

  return {
    /** Whether a project's list is open, and whether it is drawn (open,
     * or still folding away). */
    isExpanded: (projectId: string) => state.expanded.includes(projectId),
    isDrawn: (projectId: string) => state.expanded.includes(projectId) || state.leaving.includes(projectId),
    toggle: (projectId: string) => dispatch({ kind: "toggle", projectId }),
  };
}
