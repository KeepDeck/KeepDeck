/**
 * The board dialog over what the boards' machines publish: which team,
 * what is open, the form, and every act — each an intent the board
 * decides, asked as the person. The view is the feed's, the open task's
 * details, links and pickers its `openTask`'s; every word and layout comes
 * from presentation. The components render what this hands them and decide
 * nothing.
 *
 * It stands beside `useTasksBoard`, the dialog over the page's own copy of
 * the board, until the switch puts the dialog on this one. The recovery of
 * an unusable store is not here: it is the store's, and the switch wires it.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { errorMessage } from "@keepdeck/plugin-api";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { useArtifactOpener } from "../artifacts/useArtifactOpener";
import { mintTaskUid } from "../ids";
import { teamsOf, type Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import type { Actor } from "../../ipc/generated/tasks/Actor";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { TaskChange } from "../../ipc/generated/tasks/TaskChange";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import {
  boardWithFoldIn,
  epicFoldsAfterOn,
  findsNothing,
  listViewOf,
  newTaskFormViewOf,
  queryOn,
  queryToolbarView,
  rowInFlightOf,
  taskDetailViewOf,
  tasksLadderOf,
  teamOnScreen,
  viewOnScreen,
  wideView,
  type RowGrip,
} from "../../presentation/tasks";
import { heldBoard, taskByKey, viewsOfTeam } from "../../presentation/tasks/boardView";
import { addLabel, attachArtifact, blockerLink, detachArtifact, removeBlocker, removeLabel } from "../../presentation/tasks/changes";
import { assigneeOf, newTaskOf, pickedOrNone, type TaskDraft } from "../../presentation/tasks/formDraft";
import { notAppliedWords } from "../../presentation/tasks/refusalWords";
import { savingBanner } from "../../presentation/tasks/words";
import { personCaller } from "./boardCaller";
import type { BoardFeed } from "./boardFeed";
import {
  useBoardError,
  useBoardPosture,
  useBoardScreen,
  useOneCopy,
  useRowDrag,
  useRowWalk,
  useTaskArtifacts,
  type EpicFolds,
  type Written,
} from "./boardDialogParts";
import { refusalOf, tasksEnableStatus } from "./enableStatus";
import { openTask, type OpenTask } from "./openTask";

/** The boards' doors the dialog asks through. */
export interface BoardDoors {
  /** An intent, decided by the board of `source`'s workspace. */
  intent(source: WriteSource, actor: Actor, roster: string[], op: Op): Promise<Asked>;
  /** What the page reads of task `id` on the board of `ws`; refused with a
   * `NotRead`. */
  task(ws: string, id: string, read: PageRead): Promise<Answered<PageAnswer>>;
}

/** The boards as the dialog reaches them: the page's feed of what they
 * publish, their doors, and the log for what a door throws that is no code. */
export interface BoardAccess {
  feed: BoardFeed;
  doors: BoardDoors;
  warn(message: string): void;
}

/** An intent applied, as its answer says. */
type Applied = Extract<Asked, { kind: "applied" }>;

/** The task open on the board of `ws`, followed by uid: opened when one is,
 * closed when another is or none, and read again at each change of it. */
function useOpenTask(access: BoardAccess, ws: string | null, task: { uid: string; id: string } | null): OpenTask | null {
  const [open, setOpen] = useState<{ ws: string; uid: string; task: OpenTask } | null>(null);
  const [, setRead] = useState(0);
  // Followed by uid: a key the task is given later is the open task's to
  // follow, not a reason to open it again — the key it is opened under is
  // the one it has when it is.
  const key = useRef<string | null>(task?.id ?? null);
  useEffect(() => {
    key.current = task?.id ?? null;
  });
  const uid = task?.uid ?? null;
  const { feed, warn } = access;
  const read = access.doors.task;
  useEffect(() => {
    if (ws === null || uid === null || key.current === null) return;
    const opened = openTask({ feed, task: read, warn }, ws, key.current);
    setOpen({ ws, uid, task: opened });
    const unsubscribe = opened.subscribe(() => setRead((n) => n + 1));
    return () => {
      unsubscribe();
      opened.close();
      setOpen((now) => (now?.task === opened ? null : now));
    };
  }, [feed, read, warn, ws, uid]);
  // Until its effect opens the task asked for now, the one opened before
  // is another task's: nothing of it is handed out.
  return open !== null && open.ws === ws && open.uid === uid ? open.task : null;
}

export function useBoardDialog(
  access: BoardAccess,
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
   * task's attachments. */
  artifactReads: ArtifactsRegistryReadPort,
  epicFolds: EpicFolds,
) {
  const { feed, doors } = access;
  const workspaceId = workspace?.id ?? null;
  const view = useSyncExternalStore(feed.subscribe, () => (workspaceId === null ? null : feed.view(workspaceId)));
  const refused = useSyncExternalStore(feed.subscribe, () => (workspaceId === null ? null : feed.refused(workspaceId)));
  const on = useSyncExternalStore(feed.subscribe, feed.on);
  // The dialog shows the workspace: the feed opens its board while the
  // boards are on, now and at each turn-on.
  useEffect(() => (workspaceId === null ? undefined : feed.watch(workspaceId)), [feed, workspaceId]);
  const enableRefusal = refusalOf(useSyncExternalStore(tasksEnableStatus.subscribe, tasksEnableStatus.last, tasksEnableStatus.last));

  const teams = workspace ? teamsOf(workspace) : [];
  const { screen, run, onScreen } = useBoardScreen(stageTeam, onFocus, onClose);
  const { chosenTeam, composing, hover } = screen;
  const knownArtifacts = useTaskArtifacts(artifactReads, workspaceId, focus);
  const { error, setError, write } = useBoardError();
  const { copying, copy } = useOneCopy();
  const { folded, foldedEpics, folds, keepPosture } = useBoardPosture(epicFolds);
  const openArtifactAt = useArtifactOpener();

  const held = heldBoard(view);
  // The team on screen follows the task the dialog is on, then the choice.
  const focused = held && focus !== null ? taskByKey(held, focus) : undefined;
  const teamId = teamOnScreen(
    teams.map((team) => team.id),
    chosenTeam,
    focused?.head.teamId ?? null,
  );
  // Taken before anything the page shows can be acted on.
  useLayoutEffect(() => {
    onScreen.current = teamId;
  });
  const caller = useMemo(() => (workspace && teamId !== null ? personCaller(workspace, teamId) : null), [workspace, teamId]);
  const roster = useMemo(() => caller?.roster ?? [], [caller]);
  const query = queryOn(screen, teamId);
  const teamTasks = useMemo(() => (held && teamId !== null ? viewsOfTeam(held, teamId) : []), [held, teamId]);

  /** An intent asked as the person; whether it was applied. Refused, or
   * not decided, it says why in the dialog's line of error. */
  const intend = useCallback(
    (op: Op, then?: (applied: Applied) => void): Promise<boolean> => {
      if (caller === null) return Promise.resolve(false);
      return write(async (): Promise<Written> => {
        let asked: Asked;
        try {
          asked = await doors.intent(caller.source, caller.actor, caller.roster, op);
        } catch (thrown: unknown) {
          // No code: whether it was done is not known, and the log says why.
          access.warn(`tasks: an intent on ${caller.source.workspace} was not answered — ${errorMessage(thrown)}`);
          return { ok: false, words: notAppliedWords({ kind: "unanswered" }) };
        }
        if (asked.kind !== "applied") return { ok: false, words: notAppliedWords(asked) };
        then?.(asked);
        return { ok: true };
      });
    },
    [access, caller, doors, write],
  );
  const change = useCallback((id: string, changes: TaskChange[]) => intend({ kind: "change", id, changes }), [intend]);

  const rowDrag = useRowDrag(
    {
      targetsOf: (id) => {
        const task = viewOnScreen(held, id, teamId);
        return task ? new Set(task.facts.moves) : null;
      },
      inFlightOf: (drag) => rowInFlightOf(drag, held, teamId, now, foldedEpics),
      move: (id, to) => void change(id, [{ kind: "status", to }]),
    },
    run,
  );

  const ladder = tasksLadderOf({
    workspaceId,
    hasTeam: teamId !== null,
    ownerUp: on,
    enableRefusal,
    view,
    refused,
    taskCount: teamTasks.length,
  });

  const open = viewOnScreen(held, focus, teamId);
  const opened = useOpenTask(access, workspaceId, open?.head ?? null);
  const detail =
    open && held
      ? taskDetailViewOf(
          open,
          { details: opened?.details() ?? null, links: opened?.links() ?? null, candidates: opened?.candidates() ?? {} },
          held,
          roster,
          now,
          knownArtifacts,
          screen.activityOpen,
          teams,
        )
      : null;
  // Stable by identity between renders that change nothing it shows: the
  // windowed list anchors the reader's place on a CHANGE of its items.
  const openId = detail?.id ?? null;
  const listItems = useMemo(
    () => (held && teamId !== null ? listViewOf(teamTasks, held, teamId, now, query, folded, openId, foldedEpics) : []),
    [held, teamTasks, teamId, now, query, folded, openId, foldedEpics],
  );
  useRowWalk(screen, listItems, openId, run);
  const form = held && teamId !== null ? newTaskFormViewOf(roster, held, teamId, screen.composeEpic) : null;

  /** The task `id` as the board on screen holds it. */
  const onBoard = (id: string) => (held ? taskByKey(held, id) : undefined);
  const teamName = (id: string) => teams.find((team) => team.id === id)?.name ?? id;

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
    /** A status group folded or unfolded; with no board held there is no
     * list, and nothing to fold. */
    fold: (status: TaskStatus) => {
      if (held) keepPosture((stored) => boardWithFoldIn(stored, status, held.facts.statuses));
    },
    foldEpic: (uid: string) => {
      if (held) epicFolds.onChange(epicFoldsAfterOn(epicFolds.folded, uid, held));
    },
    folds,
    filters: queryToolbarView(query),
    nothingFound: findsNothing(
      teamTasks.map((task) => task.head),
      query,
    ),
    /** A label clicked on a row narrows the view to it; clicking the one
     * that already does, or clearing its chip, widens it again. */
    pickLabel: (label: string | null) => run({ type: "label", label }),
    composing,
    compose: () => run({ type: "compose" }),
    /** The form, opened in an epic: the epic picked for the new task. */
    composeIn: (epicId: string) => run({ type: "compose", epic: epicId }),
    /** Put a task under the epic a pick names, or under none. */
    setParent: (taskId: string, picked: string) => void change(taskId, [{ kind: "parent", to: pickedOrNone(picked) }]),
    cancelCompose: () => run({ type: "cancelCompose" }),
    toggleCompose: () => run({ type: "toggleCompose" }),
    wide: wideView(screen, detail !== null),
    toggleWide: () => run({ type: "toggleWide", detailOpen: detail !== null }),
    toggleActivity: () => run({ type: "toggleActivity" }),
    narrow: () => run({ type: "narrow" }),
    form,
    error,
    /** How the board stands with its store, while it owes it anything. */
    unsaved: held ? savingBanner(held.saving) : null,
    move: (taskId: string, to: TaskStatus) => void change(taskId, [{ kind: "status", to }]),
    assign: (taskId: string, assignee: string) => void change(taskId, [{ kind: "assign", assignee: assigneeOf(assignee) }]),
    setPriority: (taskId: string, to: TaskPriority) => void change(taskId, [{ kind: "priority", to }]),
    /** Resolves to whether the title was taken; the field opens again on
     * the typed one when not. */
    rename: (taskId: string, title: string): Promise<boolean> => change(taskId, [{ kind: "title", to: title }]),
    comment: (taskId: string, body: string) => change(taskId, [{ kind: "comment", body }]),
    attachArtifact: (taskId: string, slug: string) => {
      const task = onBoard(taskId);
      if (task) void change(taskId, [attachArtifact(task.head, slug)]);
    },
    /** Link two tasks by a blocker link, `side` as the first stands on it:
     * the change goes to whichever of them waits (`blockerLink`). */
    link: (taskId: string, otherId: string, side: BlockerSide) => {
      const task = onBoard(taskId);
      const other = onBoard(otherId);
      if (!task || !other) return;
      const { taskId: waiting, change: link } = blockerLink(task.head, other.head, side);
      void change(waiting, [link]);
    },
    unblock: (taskId: string, blockerId: string) => void change(taskId, [removeBlocker(blockerId)]),
    /** Resolves to whether the label landed; the field clears only then. */
    addLabel: (taskId: string, label: string): Promise<boolean> => change(taskId, [addLabel(label)]),
    removeLabel: (taskId: string, label: string) => void change(taskId, [removeLabel(label)]),
    detachArtifact: (taskId: string, slug: string) => {
      const task = onBoard(taskId);
      if (task) void change(taskId, [detachArtifact(task.head, slug)]);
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
    duplicate: (taskId: string) =>
      copy(() =>
        intend({ kind: "duplicate", id: taskId, uid: mintTaskUid() }, (applied) => {
          const made = applied.tasks[0]?.task;
          if (made) run({ type: "row", id: made.id, open: null });
        }),
      ),
    copying,
    /** Hand a task to another team; once it has left this board, the panel
     * closes. */
    transfer: (taskId: string, toTeam: string) => {
      const task = onBoard(taskId);
      if (!task) return;
      const teamsOfMove = {
        from: { id: task.head.teamId, name: teamName(task.head.teamId) },
        to: { id: toTeam, name: teamName(toTeam) },
      };
      void intend({ kind: "transfer", id: taskId, teams: teamsOfMove }, () => run({ type: "close" }));
    },
    /** The form's draft, put on the team on screen; the task made opens. */
    create: async (draft: TaskDraft) => {
      if (!held || teamId === null) return;
      await intend({ kind: "create", task: { ...newTaskOf(draft, held.facts.underEpic), teamId }, uid: mintTaskUid() }, (applied) => {
        const made = applied.tasks[0]?.task;
        if (made) run({ type: "created", id: made.id });
      });
    },
  };
}

export type BoardDialog = ReturnType<typeof useBoardDialog>;
