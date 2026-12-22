/**
 * The task board dialog's wiring that reads no board: the screen and its
 * one machine, the row drag's pointer facts, the J / K walk, the open
 * task's attachments, the list's folds, and the act refused last.
 * None of it asks what the board says; reading the board is the caller's
 * (`useBoardDialog`).
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { artifactChanges } from "../artifacts/changes";
import { createOneSend } from "./oneSend";
import { artifactsDoorOpen } from "../artifacts/door";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { useSettings } from "../useSettings";
import { useDragManager, type DragPoint } from "../../ui/dragManager";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { isOpenPickerTarget, isTypingTarget } from "../../ui/typingTarget";
import type { TasksBy } from "../../domain/deck";
import { DEFAULT_SETTINGS } from "../../domain/settings";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import {
  BOARD_ORDER,
  DRAG_THRESHOLD_PX,
  DROP_ECHO_MS,
  IDLE,
  dragOutlived,
  dropEchoOf,
  foldedGroupsOf,
  liftRow,
  moveRow,
  refusalAfter,
  releaseRow,
  rowStepOf,
  screenReducer,
  stepRow,
  tasksKey,
  walksRows,
  withdrawnRefusal,
  type TasksKey,
  type ArtifactsRegistry,
  type DragState,
  type DropEcho,
  type ListItem,
  type Moved,
  type Place,
  type RowGrip,
  type RowInFlight,
  type RowMoves,
  type ScreenAction,
  type ScreenOutcome,
  type ScreenState,
  type ShownTeam,
  type TeamChoice,
  type Touched,
  type Written,
} from "../../presentation/tasks";
import type { HeldBoard } from "../../presentation/tasks/boardView";

/** How the list of the workspace's board is laid out, as the deck keeps it —
 * the workspace's view: what it is grouped by and what is folded in it, with
 * the writes of both. */
export interface BoardFolds {
  by: TasksBy;
  onBy(by: TasksBy): void;
  /** The parents folded in the list by parent, by uid; a new list is
   * `parentFoldsAfter`'s. */
  epics: readonly string[];
  onEpics(uids: readonly string[]): void;
  /** The status groups, by team, and those of the list of all (`choiceKey`); a new list is `groupFoldsAfterOn`'s. */
  groups: Readonly<Record<string, readonly string[]>>;
  onGroups(key: string, groups: readonly string[]): void;
}

/**
 * The screen's state, ONE value, every transition the presentation
 * machine's; this applies what it answers. A ref mirrors it so a sequence
 * of actions within one event sees its own effects, and no decision runs
 * inside a React updater. `onScreen` is what the board resolved on the
 * last render — what the person was looking at when they acted, and what
 * the machine pins as their choice; the caller takes it once each render
 * is kept. `opensOn` is asked once, as the board opens.
 */
export function useBoardScreen(opensOn: () => ScreenState, onFocus: (taskId: string | null) => void, onClose: () => void) {
  const [screen, setScreen] = useState(opensOn);
  const screenRef = useRef<ScreenState>(screen);
  const onScreen = useRef<TeamChoice | null>(null);
  const run = useCallback(
    (action: ScreenAction): ScreenOutcome => {
      const outcome = screenReducer(screenRef.current, action, onScreen.current);
      screenRef.current = outcome.state;
      setScreen(outcome.state);
      if (outcome.focus !== undefined) onFocus(outcome.focus);
      if (outcome.closeDialog) onClose();
      return outcome;
    },
    [onFocus, onClose],
  );
  // Off the screen — Tasks closed, or on another workspace — its form is
  // left like any other way: an answer on its way to it opens nothing.
  useLayoutEffect(
    () => () => {
      screenRef.current = { ...screenRef.current, composing: false };
    },
    [],
  );
  return { screen, run, onScreen };
}

/** The workspace's artifacts, for the attachments of the open task and of
 * the one in the form: read while either is open and again when the registry
 * changes. A list once read stands until the next answer. */
export function useTaskArtifacts(
  artifactReads: ArtifactsRegistryReadPort,
  workspaceId: string | null,
  focus: string | null,
  composing: boolean,
): ArtifactsRegistry {
  const on = artifactsDoorOpen(useSettings());
  const [artifacts, setArtifacts] = useState<{ ws: string; registry: ArtifactsRegistry } | null>(null);
  const artifactRevision = useSyncExternalStore(artifactChanges.subscribe, artifactChanges.revision, artifactChanges.revision);
  useEffect(() => {
    if (!on || workspaceId === null || (focus === null && !composing)) return;
    let live = true;
    void artifactReads
      .list({ workspaceId })
      .then((rows) => {
        if (live) setArtifacts({ ws: workspaceId, registry: { kind: "read", artifacts: rows } });
      })
      .catch(() => {
        if (live) setArtifacts({ ws: workspaceId, registry: { kind: "failed" } });
      });
    return () => {
      live = false;
    };
  }, [on, artifactReads, workspaceId, focus, composing, artifactRevision]);
  if (!on) return { kind: "off" };
  return artifacts !== null && artifacts.ws === workspaceId ? artifacts.registry : { kind: "reading" };
}

/**
 * What the list `key` folds, a team's or that of all (`choiceKey`): its status groups,
 * the workspace's view, kept across openings and launches. A
 * team whose groups the person has not touched folds what the app-wide
 * setting of earlier builds holds, or the default; the setting is read and
 * never written. `folded` is one token of the person's folds too: the list
 * eases a change of it, and only that. Another team's folds are another list's (`TaskList` is keyed by the team).
 */
export function useBoardPosture(boardFolds: BoardFolds, key: string | null) {
  const setting = (useSettings() ?? DEFAULT_SETTINGS).tasksBoard;
  const own = key === null ? undefined : boardFolds.groups[key];
  const groups = useMemo(() => foldedGroupsOf(own, setting), [own, setting]);
  const folded = useMemo(() => new Set(groups), [groups]);
  return { groups, folded };
}

/** The first row of the list seen whole, from under its pinned headings;
 * null for a list at its very top. */
function firstRowInView(surface: HTMLElement | null): string | null {
  const list = surface?.querySelector<HTMLElement>(".tasks__list");
  if (!list || list.scrollTop <= 0) return null;
  const headings = [...list.querySelectorAll(".tasks__list-pinned, .tasks__work-pinned")].map((layer) => layer.getBoundingClientRect().bottom);
  const edge = Math.max(list.getBoundingClientRect().top, ...headings);
  const rows = [...list.querySelectorAll<HTMLElement>(".tasks__row-open[data-item-focus]")];
  // Half a pixel off is where a scroll may stop.
  return rows.find((row) => (row.closest(".tasks__row") ?? row).getBoundingClientRect().top >= edge - 1)?.dataset.itemFocus ?? null;
}

/** J / K and the arrows walk the list's rows, the open task following —
 * which press does, `rowStepOf` says. Never under a layer that stands over
 * the dialog's `surface`: a confirm's task must not change under it. */
export function useRowWalk(
  surface: RefObject<HTMLElement | null>,
  screen: ScreenState,
  listItems: readonly ListItem[],
  openId: string | null,
  run: (action: ScreenAction) => unknown,
): void {
  const walks = walksRows(screen);
  // Where the person pressed last. WebKit gives a pressed button or text no
  // focus: it goes to whatever around it takes one, and that is a key's
  // target then — while the page itself scrolls what was pressed.
  const pressed = useRef<Node | null>(null);
  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      pressed.current = event.target instanceof Node ? event.target : null;
    };
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => window.removeEventListener("pointerdown", onPointerDown, true);
  }, []);
  useEffect(() => {
    if (!walks) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (isBehindModalLayer(surface.current)) return;
      // The press says more than the target only from inside it: one gone
      // from the page, or left by the focus, says nothing.
      const at = event.target instanceof Node && event.target.contains(pressed.current) ? pressed.current : event.target;
      const inCard = at instanceof Element && at.closest(".tasks__detail") !== null;
      const step = rowStepOf({
        code: event.code,
        metaKey: event.metaKey,
        ctrlKey: event.ctrlKey,
        altKey: event.altKey,
        inField: isTypingTarget(event.target),
        taken: event.defaultPrevented || isOpenPickerTarget(at),
        inCard,
      });
      if (step === null) return;
      // A label or a blockers' sign stands beside its row's own control.
      const row = event.target instanceof Element ? event.target.closest(".tasks__list-item")?.querySelector<HTMLElement>("[data-item-focus]") : null;
      const next = stepRow(listItems, openId, step, row?.dataset.itemFocus ?? null, openId === null ? firstRowInView(surface.current) : null);
      if (next === null) return;
      event.preventDefault();
      run({ type: "row", id: next, open: null, step: true, ...(inCard && { from: "card" }) });
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [surface, walks, listItems, openId, run]);
}

/** The keys that are the whole window's (`tasksKey`), handed to `onKey`.
 * Never under a layer that stands over the dialog's `surface`. */
export function useWindowKeys(surface: RefObject<HTMLElement | null>, onKey: (key: TasksKey) => void): void {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const key = tasksKey(event);
      if (key === null || isBehindModalLayer(surface.current)) return;
      event.preventDefault();
      onKey(key);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [surface, onKey]);
}

/** The status group whose heading or row is at `point` — each names it in
 * its `data-drop-group` — or null. */
function dropGroupAt(point: DragPoint): TaskStatus | null {
  const named = document.elementFromPoint(point.x, point.y)?.closest<HTMLElement>("[data-drop-group]")?.dataset.dropGroup;
  return BOARD_ORDER.find((status) => status === named) ?? null;
}

/** What the drag reads of the board on screen. */
export interface RowDragBoard {
  /** Where row `id` stands and may be dropped, or null for a row the
   * screen's board does not show. */
  movesOf(id: string): RowMoves | null;
  /** The row `drag` carries, as the board on screen shows it — null once it
   * left that board. */
  inFlightOf(drag: DragState): RowInFlight | null;
  /** A drop asked to move row `id` to `to`. */
  move(id: string, to: TaskStatus): void;
}

/**
 * A row dragged the way a pane is: pointer events, not HTML5 drag — the
 * webview hands the deck no native drags (the OS drop router owns them).
 * The press is the app's drag manager's: its threshold, what ends it — an
 * Escape, the window lost — and the click after it. What a drag's start,
 * its moves and its release DO is the presentation machine's (`rowDrag`);
 * this feeds it the manager's facts. A release drops on the group the drag
 * shows as under the pointer: the list says it as the pointer moves, and it
 * is looked up again as the list scrolls on under a still one. The
 * ref is the state read by handlers — never a React updater, which
 * StrictMode runs twice and which must not perform IO.
 */
export function useRowDrag(board: RowDragBoard, run: (action: ScreenAction) => unknown) {
  const drags = useDragManager();
  const [drag, setDrag] = useState<DragState>(IDLE);
  const dragRef = useRef<DragState>(IDLE);
  const updateDrag = useCallback((next: DragState) => {
    dragRef.current = next;
    setDrag(next);
  }, []);
  // The group the pointer is over, as last said by the list or found after
  // a scroll: what the drag shows under it and drops on, one fact.
  const overRef = useRef<TaskStatus | null>(null);
  // The press this hook handed the manager: how it ends it quietly.
  const endRef = useRef<(() => void) | null>(null);
  // The manager's callbacks read the board and the screen as they stand
  // when they run, taken once each render is kept.
  const latest = useRef({ board, run });
  useEffect(() => {
    latest.current = { board, run };
  });

  /** The drag is over, however it ended: nothing flies, no group is under it. */
  const settle = useCallback(() => {
    updateDrag(IDLE);
    latest.current.run({ type: "hover", status: null, dragging: false });
  }, [updateDrag]);

  const hover = useCallback((status: TaskStatus | null) => {
    overRef.current = status;
    latest.current.run({ type: "hover", status, dragging: dragRef.current.kind === "dragging" });
  }, []);

  const inFlight = board.inFlightOf(drag);
  // The task in flight left the board on screen: the drag has nothing to
  // drop, and its press ends.
  useEffect(() => {
    if (dragOutlived(dragRef.current, inFlight) === null) return;
    endRef.current?.();
    settle();
  }, [inFlight, settle]);

  // Unmounted, the dialog ends the press it holds.
  useEffect(() => () => endRef.current?.(), []);

  return {
    drag,
    inFlight,
    /** Row `taskId` was pressed by `event`, held at `grip`: it becomes a
     * drag once the pointer travels. */
    press: (event: PointerEvent, taskId: string, grip: RowGrip) => {
      const end = drags.start(event, {
        source: taskId,
        startThresholdPx: DRAG_THRESHOLD_PX,
        onStart: ({ current }) => {
          const lifted = liftRow(taskId, current.x, current.y, grip, latest.current.board.movesOf(taskId));
          updateDrag(lifted);
          // Its task is gone: nothing to carry, and the press is over.
          if (lifted.kind === "idle") endRef.current?.();
          // In flight, it shows the group the pointer is over as under it —
          // the one it drops on — though the list named it before the drag.
          else latest.current.run({ type: "hover", status: overRef.current, dragging: true });
        },
        onMove: ({ current }) => updateDrag(moveRow(dragRef.current, current.x, current.y)),
        // The list went on under a still pointer: another group may be there.
        onEdgeScroll: ({ current }) => {
          const under = dropGroupAt(current);
          if (under !== overRef.current) hover(under);
        },
        onDrop: () => {
          // One release is one outcome: decided from the refs, applied once, here.
          const move = releaseRow(dragRef.current, overRef.current);
          settle();
          // The group it goes into keeps its fold: the person's own act, never a
          // drop's (user) — a folded one counts the task in its heading.
          if (move) latest.current.board.move(move.id, move.to);
        },
        onCancel: settle,
      });
      // A press refused leaves the hook's own press, and its end, as they were.
      if (end) endRef.current = end;
    },
    /** The pointer is over a status group, or over none. */
    hover,
  };
}

/** What the list says of the row dropped last, for `DROP_ECHO_MS`: asked
 * once, of the first board that has the move (`dropEchoOf`) — asked for
 * longer, a group folded by hand later would start one. The next drop ends
 * it, and so does another team's list. */
export function useDropEcho(board: HeldBoard | null, shown: readonly ShownTeam[], items: readonly ListItem[]) {
  const [moved, landed] = useState<Moved | null>(null);
  const [echo, setEcho] = useState<DropEcho | null>(null);
  const forget = useCallback(() => {
    landed(null);
    setEcho(null);
  }, []);
  const teams = shown.map((team) => team.id).join(" ");
  const [on, setOn] = useState(teams);
  if (on !== teams) {
    setOn(teams);
    forget();
  }
  useEffect(() => {
    if (moved === null || board === null || shown.length === 0) return;
    const said = dropEchoOf(moved, board, shown, items);
    if (said === "later") return;
    landed(null);
    setEcho(said);
  }, [moved, board, shown, items]);
  useEffect(() => {
    if (echo === null) return;
    const timer = window.setTimeout(() => setEcho(null), DROP_ECHO_MS);
    return () => window.clearTimeout(timer);
  }, [echo]);
  return { echo, landed, forget };
}

/** The person's act refused last, held while they stay where they are
 * (`refusalAfter`). `act` does one and answers what became of it. */
export function useActRefusal({ task, team, composing }: Place) {
  const [held, tell] = useReducer(refusalAfter, { place: { task, team, composing }, refusal: null });
  useEffect(() => tell({ type: "at", place: { task, team, composing } }), [task, team, composing]);
  const act = useCallback(async (touched: Touched, work: () => Promise<Written>): Promise<Written> => {
    const result = await work();
    tell(result.ok ? { type: "done" } : { type: "refused", refusal: { ...touched, why: result.why } });
    return result;
  }, []);
  /** Changes the board withdrew after they were taken. */
  const withdrawn = useCallback((notices: readonly Notice[]) => {
    const refusal = withdrawnRefusal(notices);
    if (refusal !== null) tell({ type: "refused", refusal });
  }, []);
  const dismiss = useCallback(() => tell({ type: "dismissed" }), []);
  return { refusal: held.refusal, act, withdrawn, dismiss };
}

/** One send at a time (`createOneSend`), for as long as the dialog is up;
 * `sending` shows the control busy. */
export function useOneSend() {
  const [sending, setSending] = useState(false);
  const [one] = useState(() => createOneSend(setSending));
  return { sending, send: one.send };
}
