import { useCallback, useLayoutEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { TasksAccess } from "./tasksFeature";
import { useTasksBoardFeed } from "./useBoardState";
import { useArtifactOpener } from "../artifacts/useArtifactOpener";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { refusalOf, tasksEnableStatus } from "./enableStatus";
import { readyBoard, type TaskProblem } from "./tasksService";
import { refusalText } from "./refusalText";
import { teamsOf, type Workspace } from "../../domain/deck";
import {
  USER_ACTOR,
  addLabel,
  attachArtifact,
  blockerLink,
  detachArtifact,
  removeBlocker,
  type BlockerSide,
  findTask,
  reachableStatuses,
  removeLabel,
  tasksOfTeam,
  type CreateTaskInput,
  type TaskChange,
  type TaskPriority,
  type TaskStatus,
} from "../../domain/tasks";
import {
  assigneeOf,
  pickedOrNone,
  boardWithFold,
  epicFoldsAfter,
  rowInFlight,
  taskOnScreen,
  listView,
  newTaskFormView,
  taskDetailView,
  tasksLadder,
  teamOnScreen,
  boardBanner,
  restoreConfirm,
  restoreView,
  queryToolbarView,
  findsNothing,
  queryOn,
  wideView,
  type RowGrip,
} from "../../presentation/tasks";
import { errorMessage } from "@keepdeck/plugin-api";
import {
  useBoardError,
  useBoardPosture,
  useBoardScreen,
  useOneCopy,
  useRowDrag,
  useRowWalk,
  useTaskArtifacts,
  type EpicFolds,
} from "./boardDialogParts";

export type { TasksAccess } from "./tasksFeature";
export type { RowGrip } from "../../presentation/tasks";
export type { EpicFolds } from "./boardDialogParts";

/**
 * The dialog's machine: which team, what is selected, the form,
 * and every write — all through the owner, all as the USER. The
 * components render what this hands them and decide nothing.
 *
 * `focus`/`onFocus` are the modal router's: a notification opens the
 * dialog on a task through the same seam a click selects one.
 */
export function useTasksBoard(
  access: TasksAccess,
  workspace: Workspace | null,
  /** The stage's open team as the dialog mounts — the screen's first
   * choice; later values are not read. */
  stageTeam: string | null,
  focus: string | null,
  onFocus: (taskId: string | null) => void,
  /** The dialog's own close — what an Escape with nothing left to peel does. */
  onClose: () => void,
  now: number,
  /** The artifacts registry as this surface may read it — for the open
   * task's attachments. Bound once at the composition root. */
  artifactReads: ArtifactsRegistryReadPort,
  epicFolds: EpicFolds,
) {
  const workspaceId = workspace?.id ?? null;
  const { service, revision, state } = useTasksBoardFeed(access, workspaceId);
  const enableRefusal = refusalOf(
    useSyncExternalStore(tasksEnableStatus.subscribe, tasksEnableStatus.last, tasksEnableStatus.last),
  );
  const teams = workspace ? teamsOf(workspace) : [];
  const { screen, run, onScreen } = useBoardScreen(stageTeam, onFocus, onClose);
  const { chosenTeam, composing, hover } = screen;
  /** The way out an unusable database offers, or null. */
  const offer = restoreView(service?.recovery() ?? null, now);
  const knownArtifacts = useTaskArtifacts(artifactReads, workspaceId, focus);
  const { error, setError, write: say } = useBoardError();
  const { copying, copy } = useOneCopy();
  const { folded, foldedEpics, folds, keepPosture } = useBoardPosture(epicFolds);
  const openArtifactAt = useArtifactOpener();

  const board = readyBoard(state);
  const unsaved = boardBanner({
    unsaved: state?.kind === "ready" ? state.unsaved : null,
    readOnly: service?.readOnly() ?? null,
  });
  // The team on screen follows the task the dialog is on, then the choice.
  const focusedTask = board && focus !== null ? (findTask(board, focus) ?? null) : null;
  const teamId = teamOnScreen(
    teams.map((team) => team.id),
    chosenTeam,
    focusedTask?.teamId ?? null,
  );
  // Taken before anything the page shows can be acted on.
  useLayoutEffect(() => {
    onScreen.current = teamId;
  });
  const query = queryOn(screen, teamId);
  const teamTasks = useMemo(
    () => (board && teamId !== null ? tasksOfTeam(board, teamId) : []),
    [board, teamId],
  );
  // The revision is the service's clock: it is a real input even though the
  // call itself only names the workspace and team. Cache the read per tick so
  // the roster keeps its identity between unrelated renders.
  const rosterCache = useRef<{
    service: typeof service;
    workspaceId: string | null;
    teamId: string | null;
    revision: number;
    roster: ReturnType<NonNullable<typeof service>["rosterOf"]>;
  } | null>(null);
  if (
    rosterCache.current === null ||
    rosterCache.current.service !== service ||
    rosterCache.current.workspaceId !== workspaceId ||
    rosterCache.current.teamId !== teamId ||
    rosterCache.current.revision !== revision
  ) {
    rosterCache.current = {
      service,
      workspaceId,
      teamId,
      revision,
      roster:
        service && workspaceId !== null && teamId !== null
          ? service.rosterOf(workspaceId, teamId)
          : [],
    };
  }
  const roster = rosterCache.current.roster;

  const write = useCallback(
    (work: () => Promise<{ ok: true } | { ok: false; refusal: TaskProblem }>) =>
      say(async () => {
        const result = await work();
        return result.ok ? result : { ok: false, words: refusalText(result.refusal) };
      }),
    [say],
  );

  /** A change through the owner as the user; whether it was accepted. */
  const apply = useCallback(
    (taskId: string, changes: TaskChange[]): Promise<boolean> => {
      if (!service || workspaceId === null) return Promise.resolve(false);
      return write(() => service.apply(workspaceId, taskId, changes, USER_ACTOR));
    },
    [service, workspaceId, write],
  );

  const rowDrag = useRowDrag(
    {
      targetsOf: (id) => {
        const task = taskOnScreen(board, id, teamId);
        return board && task ? new Set(reachableStatuses(task, USER_ACTOR, { board, roster, at: now })) : null;
      },
      inFlightOf: (drag) => rowInFlight(drag, board, teamId, now, foldedEpics),
      move: (id, to) => void apply(id, [{ kind: "status", to }]),
    },
    run,
  );

  const ladder = tasksLadder({
    workspaceId,
    hasTeam: teamId !== null,
    ownerUp: service !== null,
    enableRefusal,
    state,
    taskCount: teamTasks.length,
  });

  const open = taskOnScreen(board, focus, teamId);
  const detail = open && board ? taskDetailView(open, board, roster, now, knownArtifacts, screen.activityOpen, teams) : null;
  // Stable by identity between renders that change nothing it shows: the
  // windowed list anchors the reader's place on a CHANGE of its items, and
  // a fresh array per pointer move re-ran that on every one.
  const openId = detail?.id ?? null;
  const listItems = useMemo(
    () => (board ? listView(teamTasks, board, now, query, folded, openId, foldedEpics) : []),
    [board, teamTasks, now, query, folded, openId, foldedEpics],
  );
  const filters = queryToolbarView(query);
  const nothingFound = findsNothing(teamTasks, query);
  useRowWalk(screen, listItems, openId, run);
  const form = newTaskFormView(roster, board, teamId, screen.composeEpic);

  return {
    ladder,
    teams: teams.map((team) => ({ id: team.id, name: team.name })),
    teamId,
    selectTeam: (id: string) => run({ type: "team", id }),
    detail,
    /** A row was clicked: opened, or put away when it was the open one. */
    select: (taskId: string) => {
      // The click that follows a drop is the same press that dragged.
      if (rowDrag.clickAfterDrag()) return;
      run({ type: "row", id: taskId, open: focus });
    },
    close: () => run({ type: "close" }),
    escape: () => {
      if (!rowDrag.putBack()) run({ type: "escape", detailOpen: detail !== null });
    },
    drag: rowDrag.drag,
    inFlight: rowDrag.inFlight,
    hover,
    /** A row was pressed: it becomes a drag once the pointer travels. */
    armDrag: (taskId: string, x: number, y: number, grip: RowGrip) => rowDrag.arm(taskId, x, y, grip),
    /** The pointer is over a status group, or over none. */
    hoverGroup: (status: TaskStatus | null) => rowDrag.hover(status),
    /** Released over a status group. */
    dropOn: (status: TaskStatus | null) => rowDrag.drop(status),
    listItems,
    fold: (status: TaskStatus) => keepPosture((stored) => boardWithFold(stored, status)),
    foldEpic: (uid: string) => {
      if (board) epicFolds.onChange(epicFoldsAfter(epicFolds.folded, uid, board));
    },
    folds,
    filters,
    nothingFound,
    /** A label clicked on a row narrows the view to it; clicking the one
     * that already does, or clearing its chip, widens it again. */
    pickLabel: (label: string | null) => run({ type: "label", label }),
    composing,
    compose: () => run({ type: "compose" }),
    /** The form, opened in an epic: the epic picked for the new task. */
    composeIn: (epicId: string) => run({ type: "compose", epic: epicId }),
    /** Put a task under the epic a pick names, or under none. */
    setParent: (taskId: string, picked: string) => void apply(taskId, [{ kind: "parent", to: pickedOrNone(picked) }]),
    cancelCompose: () => run({ type: "cancelCompose" }),
    toggleCompose: () => run({ type: "toggleCompose" }),
    wide: wideView(screen, detail !== null),
    toggleWide: () => run({ type: "toggleWide", detailOpen: detail !== null }),
    toggleActivity: () => run({ type: "toggleActivity" }),
    narrow: () => run({ type: "narrow" }),
    form,
    error,
    unsaved,
    /** The way out an unusable database offers, or null. */
    restore: offer,
    /** Its confirm, while it is asked about. */
    restoreConfirm: restoreConfirm(screen, offer),
    askRestore: () => run({ type: "askRestore" }),
    cancelRestore: () => run({ type: "cancelRestore" }),
    /** The person confirmed it: their choice takes the database's place. */
    confirmRestore: () => {
      if (!run({ type: "confirmRestore" }).restore || !service || !offer) return;
      void service.restore(offer.choice).then(() => setError(null), (e: unknown) => setError(errorMessage(e)));
    },
    move: (taskId: string, to: TaskStatus) => void apply(taskId, [{ kind: "status", to }]),
    assign: (taskId: string, assignee: string) => void apply(taskId, [{ kind: "assign", assignee: assigneeOf(assignee) }]),
    setPriority: (taskId: string, to: TaskPriority) => void apply(taskId, [{ kind: "priority", to }]),
    rename: (taskId: string, title: string): Promise<boolean> => apply(taskId, [{ kind: "title", to: title }]),
    comment: (taskId: string, body: string) => apply(taskId, [{ kind: "comment", body }]),
    attachArtifact: (taskId: string, slug: string) => {
      const task = board ? findTask(board, taskId) : undefined;
      if (!task) return;
      void apply(taskId, [attachArtifact(task, slug)]);
    },
    /** Link two tasks by a blocker link, `side` as the first stands on it:
     * the change goes to whichever of them waits (`blockerLink`). */
    link: (taskId: string, otherId: string, side: BlockerSide) => {
      const task = board ? findTask(board, taskId) : undefined;
      const other = board ? findTask(board, otherId) : undefined;
      if (!task || !other) return;
      const { taskId: waiting, change } = blockerLink(task, other, side);
      void apply(waiting, [change]);
    },
    unblock: (taskId: string, blockerId: string) => void apply(taskId, [removeBlocker(blockerId)]),
    /** Resolves to whether the label landed; the field clears only then. */
    addLabel: (taskId: string, label: string): Promise<boolean> => apply(taskId, [addLabel(label)]),
    removeLabel: (taskId: string, label: string) => void apply(taskId, [removeLabel(label)]),
    detachArtifact: (taskId: string, slug: string) => {
      const task = board ? findTask(board, taskId) : undefined;
      if (!task) return;
      void apply(taskId, [detachArtifact(task, slug)]);
    },
    /** Open an attached artifact in the browser — the registry's own
     * ladder resolves the live address at the click. */
    openArtifact: (slug: string) => {
      if (workspaceId === null) return;
      void openArtifactAt(workspaceId, slug)
        .then(() => setError(null))
        .catch((e: unknown) => setError(errorMessage(e)));
    },
    /** Copy a task as a fresh one and open the copy — in the panel as it
     * stands (wide stays wide). One copy per press (`useOneCopy`). */
    duplicate: (taskId: string) => {
      if (!service || workspaceId === null) return;
      copy(() =>
        write(async () => {
          const result = await service.duplicate(workspaceId, taskId, USER_ACTOR);
          if (result.ok) run({ type: "row", id: result.task.id, open: null });
          return result;
        }),
      );
    },
    copying,
    /** Hand a task to another team; on success it has left this board, so
     * the panel closes. */
    transfer: (taskId: string, teamId: string) => {
      if (!service || workspaceId === null) return;
      void write(async () => {
        const result = await service.transfer(workspaceId, taskId, teamId, USER_ACTOR);
        if (result.ok) run({ type: "close" });
        return result;
      });
    },
    create: async (input: Omit<CreateTaskInput, "teamId">) => {
      if (!service || workspaceId === null || teamId === null) return;
      await write(async () => {
        const result = await service.create(workspaceId, { ...input, teamId }, USER_ACTOR);
        if (result.ok) run({ type: "created", id: result.task.id });
        return result;
      });
    },
  };
}

export type TasksBoard = ReturnType<typeof useTasksBoard>;
