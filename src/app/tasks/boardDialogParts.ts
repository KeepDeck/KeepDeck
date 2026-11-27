/**
 * The task board dialog's wiring that reads no board: the screen and its
 * one machine, the row drag's pointer facts, the J / K walk, the open
 * task's attachments, the list's folds, and the dialog's one line of error.
 * Whichever board the dialog shows — the page's own copy or what the
 * boards' machines publish — it wires these the same way, so they live
 * once, here; the board's readers are the caller's.
 */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { artifactChanges } from "../artifacts/changes";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { useSettings, useSettingsNow, useSettingsWrite } from "../useSettings";
import { isTypingTarget } from "../../ui/typingTarget";
import { DEFAULT_SETTINGS, type TasksBoardSettings } from "../../domain/settings";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import {
  IDLE,
  armRow,
  boardFolded,
  clickDisbelieved,
  dragOutlived,
  escapeDrag,
  initialScreen,
  moveRow,
  releaseRow,
  rowStepOf,
  screenReducer,
  stepRow,
  walksRows,
  type ArtifactRef,
  type DragState,
  type ListItem,
  type RowGrip,
  type RowInFlight,
  type ScreenAction,
  type ScreenOutcome,
  type ScreenState,
} from "../../presentation/tasks";

/** The workspace's folded epics, as the deck keeps them — the workspace's
 * view — and the write of a new list (`epicFoldsAfterOn`'s). */
export interface EpicFolds {
  folded: readonly string[];
  onChange(uids: readonly string[]): void;
}

/**
 * The screen's state, ONE value, every transition the presentation
 * machine's; this applies what it answers. A ref mirrors it so a sequence
 * of actions within one event sees its own effects, and no decision runs
 * inside a React updater. `onScreen` is the team the board resolved on the
 * last render — what the person was looking at when they acted, and what
 * the machine pins as their choice; the caller takes it once each render
 * is kept.
 */
export function useBoardScreen(stageTeam: string | null, onFocus: (taskId: string | null) => void, onClose: () => void) {
  const [screen, setScreen] = useState(() => initialScreen(stageTeam));
  const screenRef = useRef<ScreenState>(screen);
  const onScreen = useRef<string | null>(null);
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
  return { screen, run, onScreen };
}

/** The workspace's artifacts, for the open task's attachments: read while a
 * task is open and again when the registry changes; empty — never an error
 * — when the artifacts feature is off. */
export function useTaskArtifacts(artifactReads: ArtifactsRegistryReadPort, workspaceId: string | null, focus: string | null): ArtifactRef[] {
  const [artifacts, setArtifacts] = useState<{ ws: string; list: ArtifactRef[] } | null>(null);
  const artifactRevision = useSyncExternalStore(artifactChanges.subscribe, artifactChanges.revision, artifactChanges.revision);
  useEffect(() => {
    if (workspaceId === null || focus === null) return;
    let live = true;
    void artifactReads
      .list({ workspaceId })
      .then((rows) => {
        if (live) setArtifacts({ ws: workspaceId, list: rows.map((row) => ({ id: row.id, title: row.title })) });
      })
      .catch(() => {
        if (live) setArtifacts({ ws: workspaceId, list: [] });
      });
    return () => {
      live = false;
    };
  }, [artifactReads, workspaceId, focus, artifactRevision]);
  return artifacts !== null && artifacts.ws === workspaceId ? artifacts.list : [];
}

/**
 * The list's posture — its folded groups — a setting kept across openings
 * and launches (user); every change reads the latest stored posture, so a
 * change that lands later never writes back a stale one. The folded epics
 * are the workspace's view: they come and go with its board, which
 * app-wide settings cannot follow. `folds` is the person's folds, of groups
 * and of epics, as ONE token: the list eases a change of it, and only that.
 */
export function useBoardPosture(epicFolds: EpicFolds) {
  const posture = (useSettings() ?? DEFAULT_SETTINGS).tasksBoard;
  const settingsNow = useSettingsNow();
  const updateSettings = useSettingsWrite();
  const folded = useMemo(() => boardFolded(posture), [posture]);
  const foldedEpics = useMemo(() => new Set(epicFolds.folded), [epicFolds.folded]);
  const folds = useMemo(() => ({ groups: folded, epics: foldedEpics }), [folded, foldedEpics]);
  const keepPosture = (change: (stored: TasksBoardSettings) => TasksBoardSettings | null) => {
    const next = change((settingsNow() ?? DEFAULT_SETTINGS).tasksBoard);
    if (next !== null) updateSettings({ tasksBoard: next });
  };
  return { folded, foldedEpics, folds, keepPosture };
}

/** J / K walk the list's rows, the open task following — never while a
 * field has the keys (a comment, a label being typed). */
export function useRowWalk(screen: ScreenState, listItems: readonly ListItem[], openId: string | null, run: (action: ScreenAction) => unknown): void {
  const walks = walksRows(screen);
  useEffect(() => {
    if (!walks) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const step = rowStepOf({
        key: event.key,
        metaKey: event.metaKey,
        ctrlKey: event.ctrlKey,
        altKey: event.altKey,
        inField: isTypingTarget(event.target),
      });
      if (step === null) return;
      const next = stepRow(listItems, openId, step);
      if (next === null) return;
      event.preventDefault();
      run({ type: "row", id: next, open: null });
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [walks, listItems, openId, run]);
}

/** What the drag reads of the board on screen. */
export interface RowDragBoard {
  /** Where row `id` may be dropped, or null for a row the screen's board
   * does not show. */
  targetsOf(id: string): ReadonlySet<TaskStatus> | null;
  /** The row `drag` carries, as the board on screen shows it — null once it
   * left that board. */
  inFlightOf(drag: DragState): RowInFlight | null;
  /** A drop asked to move row `id` to `to`. */
  move(id: string, to: TaskStatus): void;
}

/**
 * A row dragged the way a pane is: pointer events, not HTML5 drag — the
 * webview hands the deck no native drags (the OS drop router owns them).
 * What a press, a move and a release DO is the presentation machine's
 * (`rowDrag`); this feeds it pointer facts. The ref is the state read by
 * handlers — never a React updater, which StrictMode runs twice and which
 * must not perform IO.
 */
export function useRowDrag(board: RowDragBoard, run: (action: ScreenAction) => unknown) {
  const [drag, setDrag] = useState<DragState>(IDLE);
  const dragRef = useRef<DragState>(IDLE);
  const updateDrag = useCallback((next: DragState) => {
    dragRef.current = next;
    setDrag(next);
  }, []);
  const dragEndedAt = useRef<number | null>(null);
  // The window's listeners read the board and the release as they stand
  // when the pointer moves, taken once each render is kept.
  const latest = useRef({ board, release: (_over: TaskStatus | null) => {} });

  /** The pointer was released over `over` (a status group, or nothing). One
   * release is one outcome: decided from the ref, applied once, here. */
  const release = (over: TaskStatus | null) => {
    const outcome = releaseRow(dragRef.current, over);
    updateDrag(outcome.state);
    if (outcome.dragged) dragEndedAt.current = Date.now();
    // The group it goes into keeps its fold: the person's own act, never a
    // drop's (user) — a folded one counts the task in its heading.
    if (outcome.move) board.move(outcome.move.id, outcome.move.to);
    run({ type: "hover", status: null, dragging: false });
  };
  useEffect(() => {
    latest.current = { board, release };
  });

  // The window's listeners live only while a row is pressed or in flight.
  useEffect(() => {
    if (drag.kind === "idle") return;
    const onMove = (event: PointerEvent) =>
      updateDrag(moveRow(dragRef.current, event.clientX, event.clientY, (id) => latest.current.board.targetsOf(id)));
    // A release anywhere ends the drag; a group's own release handler (the
    // drop) runs first, in the bubble phase before the window's.
    const onUp = () => latest.current.release(null);
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
  }, [drag.kind, updateDrag]);

  const inFlight = board.inFlightOf(drag);
  // The task in flight left the board on screen: the drag has nothing to drop.
  useEffect(() => {
    const ended = dragOutlived(dragRef.current, inFlight);
    if (ended === null) return;
    updateDrag(ended);
    run({ type: "hover", status: null, dragging: false });
  }, [inFlight, updateDrag, run]);

  return {
    drag,
    inFlight,
    /** A row was pressed: it becomes a drag once the pointer travels. */
    arm: (taskId: string, x: number, y: number, grip: RowGrip) => updateDrag(armRow(taskId, x, y, grip)),
    /** The pointer is over a status group, or over none. */
    hover: (status: TaskStatus | null) => run({ type: "hover", status, dragging: dragRef.current.kind === "dragging" }),
    /** Released over a status group. */
    drop: release,
    /** An Escape while a row is pressed or in flight puts it back — the
     * release that follows is the same press, and its click opens nothing.
     * Answers whether it did; the screen peels its own layer otherwise. */
    putBack: (): boolean => {
      const back = escapeDrag(dragRef.current);
      if (back === null) return false;
      updateDrag(back);
      dragEndedAt.current = Date.now();
      run({ type: "hover", status: null, dragging: false });
      return true;
    },
    /** Whether a click now is the press that just dragged. */
    clickAfterDrag: () => clickDisbelieved(dragEndedAt.current, Date.now()),
  };
}

/** What a write answered: done, or refused with the words to say. */
export type Written = { ok: true } | { ok: false; words: string };

/** The dialog's one line of error: the words of the last write refused,
 * cleared by the next that lands. */
export function useBoardError() {
  const [error, setError] = useState<string | null>(null);
  const write = useCallback(async (work: () => Promise<Written>): Promise<boolean> => {
    const result = await work();
    setError(result.ok ? null : result.words);
    return result.ok;
  }, []);
  return { error, setError, write };
}

/** One copy at a time: a second press while one is on its way does nothing,
 * since a copy cannot be taken back. `copying` shows the control busy. */
export function useOneCopy() {
  const out = useRef(false);
  const [copying, setCopying] = useState(false);
  const copy = (work: () => Promise<unknown>) => {
    if (out.current) return;
    out.current = true;
    setCopying(true);
    void work().finally(() => {
      out.current = false;
      setCopying(false);
    });
  };
  return { copying, copy };
}
