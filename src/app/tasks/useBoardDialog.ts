/**
 * The board dialog over what the boards' machines publish: which team,
 * what is open, the form, and every act — each an intent the board
 * decides, asked as the person. The view is the feed's, the open task's
 * details, links and pickers its `openTask`'s; every word and layout comes
 * from presentation. The components render what this hands them and decide
 * nothing.
 *
 * A store that cannot be used is offered its way out here: what it can be
 * recovered from is the store's own answer, asked while its facts say it is
 * not ready; restoring is the person's act, confirmed.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { errorMessage } from "@keepdeck/plugin-api";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { useArtifactOpener } from "../artifacts/useArtifactOpener";
import { mintTaskUid } from "../ids";
import { teamsOf, type Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import { writeText } from "../../ipc/clipboard";
import type { Asker } from "../../ipc/generated/shell/Asker";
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
  epicFoldsAfterOn,
  findsNothing,
  focusOn,
  groupFoldsAfterOn,
  listViewOf,
  newTaskFormViewOf,
  queryOn,
  queryToolbarView,
  layerOn,
  filterOpen,
  filterPick,
  startingTeam,
  teamPick,
  teamPickOpen,
  type BoardTarget,
  formPickOn,
  restoreConfirm,
  restoreView,
  returnPlace,
  rowInFlightOf,
  taskDetailViewOf,
  tasksLadderOf,
  teamOnScreen,
  trailOn,
  trailTarget,
  trailViewOf,
  viewOnScreen,
  wideView,
  type CardLayer,
  type FormPick,
  type TaskFocus,
  type TrailPlace,
  type TrailStep,
} from "../../presentation/tasks";
import { recoveryOf, storeUnusable, type Recovery } from "../../presentation/tasks/boardReadModels";
import type { Store } from "../../ipc/generated/tasks/Store";
import { storeErrorWords } from "../../presentation/tasks/boardWords";
import { isNotRead, isStoreError } from "../../ipc/tasks";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { StoreStatus } from "../../ipc/generated/tasks/StoreStatus";
import { heldBoard, taskByKey, viewsOfTeam } from "../../presentation/tasks/boardView";
import { addLabel, attachArtifact, blockerLink, detachArtifact, removeBlocker, removeLabel } from "../../presentation/tasks/changes";
import { assigneeOf, newTaskOf, pickedOrNone, type TaskDraft } from "../../presentation/tasks/formDraft";
import { PERSON, notAppliedWords } from "../../presentation/tasks/refusalWords";
import { savingBanner, teamNameIn } from "../../presentation/tasks/words";
import { personCaller } from "./boardCaller";
import type { BoardFeed } from "./boardFeed";
import type { BoardMemory } from "./boardMemory";
import {
  useBoardError,
  useBoardPosture,
  useBoardScreen,
  useOneSend,
  useRowDrag,
  useRowWalk,
  useTaskArtifacts,
  type BoardFolds,
  type Written,
} from "./boardDialogParts";
import { useSettings } from "../useSettings";
import { tasksDoorOpen } from "./door";
import { useTasksEnableRefusal } from "./useTasksEnableStatus";
import { openTask, type OpenTask } from "./openTask";

/** The boards' doors the dialog asks through. */
export interface BoardDoors {
  /** An intent, decided by the board of `source`'s workspace. */
  intent(source: WriteSource, asker: Asker, roster: string[], op: Op): Promise<Asked>;
  /** What the page reads of task `id` on the board of `ws`; refused with a
   * `NotRead`. */
  task(ws: string, id: string, read: PageRead): Promise<Answered<PageAnswer>>;
  /** What a task made now on `team`, under `epic` or none, could wait on;
   * refused with a `NotRead`. */
  newBlockers(ws: string, team: string, epic: string | null): Promise<Answered<string[]>>;
  /** A capped field as it is typed, as the board measures it. */
  measure(field: CappedField, text: string): Promise<Measure>;
  /** A label as it is typed, as the board would keep it. */
  measureLabel(text: string): Promise<LabelMeasure>;
  /** How the task database stands, with its backups while it cannot be
   * used. */
  status(): Promise<StoreStatus>;
  /** The backup taken at `at`, in place of a database that cannot be used;
   * refused with a `StoreError`. */
  restoreBackup(at: number): Promise<void>;
  /** An empty database, in place of one that cannot be used; refused with
   * a `StoreError`. */
  startEmpty(): Promise<void>;
}

/** The boards as the dialog reaches them: the page's feed of what they
 * publish, their doors, and the log for what a door throws that is no code. */
export interface BoardAccess {
  feed: BoardFeed;
  doors: BoardDoors;
  /** What is kept for the person while the dialog is closed. */
  memory: BoardMemory;
  warn(message: string): void;
}

/** An intent applied, as its answer says. */
type Applied = Extract<Asked, { kind: "applied" }>;

/** What the person can recover the task database from while the store's
 * facts say it cannot be used (`storeUnusable`): the store's own answer,
 * asked at each fact it publishes so — whether a restore is taken is the
 * answer's to say (`recoveryOf`). An answer is kept for the fact it was
 * asked at, and offered under no other. */
function useStoreRecovery(access: BoardAccess): Recovery | null {
  const { feed, warn } = access;
  const status = access.doors.status;
  const store = useSyncExternalStore(feed.subscribe, feed.store);
  const unusable = storeUnusable(store) ? store : null;
  const [asked, setAsked] = useState<{ at: Store; recovery: Recovery | null } | null>(null);
  useEffect(() => {
    if (unusable === null) return;
    let current = true;
    status().then(
      (answer) => {
        if (current) setAsked({ at: unusable, recovery: recoveryOf(answer) });
      },
      (error: unknown) => warn(`tasks: the task database's state was not read — ${errorMessage(error)}`),
    );
    return () => {
      current = false;
    };
  }, [status, warn, unusable]);
  return asked !== null && asked.at === unusable ? asked.recovery : null;
}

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
  /** The team the dialog's door named and the one the stage has open, as
   * the board opens; later values are not read. */
  openedOn: { target: BoardTarget | null; stageTeam: string | null },
  /** The task the dialog is on, of whichever workspace it was opened in. */
  dialogFocus: TaskFocus | null,
  /** The board of `workspaceId` opened a task, or put its own away. */
  onFocus: (workspaceId: string, taskId: string | null) => void,
  /** The dialog's own close — what an Escape with nothing left to peel does. */
  onClose: () => void,
  now: number,
  /** The artifacts registry as this surface may read it — for the open
   * task's attachments. */
  artifactReads: ArtifactsRegistryReadPort,
  boardFolds: BoardFolds,
  /** The dialog's own node: a key pressed under a layer over it is not its. */
  surface: RefObject<HTMLElement | null>,
) {
  const { feed, doors } = access;
  const workspaceId = workspace?.id ?? null;
  const focus = focusOn(dialogFocus, workspaceId);
  const focusHere = useCallback(
    (taskId: string | null) => {
      if (workspaceId !== null) onFocus(workspaceId, taskId);
    },
    [onFocus, workspaceId],
  );
  const view = useSyncExternalStore(feed.subscribe, () => (workspaceId === null ? null : feed.view(workspaceId)));
  const refused = useSyncExternalStore(feed.subscribe, () => (workspaceId === null ? null : feed.refused(workspaceId)));
  const on = useSyncExternalStore(feed.subscribe, feed.on);
  // The dialog shows the workspace: the feed opens its board while the
  // boards are on, now and at each turn-on.
  useEffect(() => (workspaceId === null ? undefined : feed.watch(workspaceId)), [feed, workspaceId]);
  const enableRefusal = useTasksEnableRefusal();
  const wanted = tasksDoorOpen(useSettings());
  /** The way out a database that cannot be used offers, or null. */
  const offer = restoreView(useStoreRecovery(access), now);

  const teams = workspace ? teamsOf(workspace) : [];
  const { screen, run, onScreen } = useBoardScreen(
    () =>
      startingTeam(
        { ...openedOn, last: workspaceId === null ? null : access.memory.lastTeam(workspaceId).read() },
        workspaceId,
        teams.map((team) => team.id),
      ),
    focusHere,
    onClose,
  );
  const { chosenTeam, composing, hover } = screen;
  const knownArtifacts = useTaskArtifacts(artifactReads, workspaceId, focus, composing);
  const { error, setError, write } = useBoardError();
  const { sending: copying, send: sendCopy } = useOneSend();
  const { sending: creating, send: sendNew } = useOneSend();
  const openArtifactAt = useArtifactOpener();

  const held = heldBoard(view);
  // The team on screen follows the task the dialog is on, then the choice.
  const focused = held && focus !== null ? taskByKey(held, focus) : undefined;
  const teamId = teamOnScreen(
    teams.map((team) => team.id),
    chosenTeam,
    focused?.head.teamId ?? null,
  );
  const { groups, folded, foldedEpics, folds } = useBoardPosture(boardFolds, teamId);
  // Taken before anything the page shows can be acted on.
  useLayoutEffect(() => {
    onScreen.current = teamId;
  });
  // Whatever brought it on screen, it is the one shown last.
  useEffect(() => {
    if (workspaceId !== null && teamId !== null) access.memory.lastTeam(workspaceId).keep(teamId);
  }, [access, workspaceId, teamId]);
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
          asked = await doors.intent(caller.source, caller.asker, caller.roster, op);
        } catch (thrown: unknown) {
          // No code: whether it was done is not known, and the log says why.
          access.warn(`tasks: an intent on ${caller.source.workspace} was not answered — ${errorMessage(thrown)}`);
          return { ok: false, words: notAppliedWords({ kind: "unanswered" }, PERSON) };
        }
        if (asked.kind !== "applied") return { ok: false, words: notAppliedWords(asked, PERSON) };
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
      inFlightOf: (drag) => rowInFlightOf(drag, held, teamId, now, query, foldedEpics),
      move: (id, to) => void change(id, [{ kind: "status", to }]),
    },
    run,
  );

  const ladder = tasksLadderOf({
    workspaceId,
    hasTeam: teamId !== null,
    wanted,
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
          {
            details: opened?.details() ?? null,
            links: opened?.links() ?? null,
            candidates: opened?.candidates() ?? {},
            refused: opened?.refused() ?? null,
          },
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
  const openUid = open?.head.uid ?? null;
  const { memory } = access;
  const commentDraft = useMemo(() => (workspaceId === null || openUid === null ? null : memory.comment(workspaceId, openUid)), [memory, workspaceId, openUid]);
  const layer = layerOn(screen, detail);
  const formPick = formPickOn(screen);
  const narrowing = filterOpen(screen);
  const choosingTeam = teamPickOpen(screen);
  const teamLabels = (teamId === null ? undefined : held?.teams[teamId]?.labels) ?? [];
  // A link, the board or the deck may change these by itself.
  useEffect(() => void run({ type: "shown", task: openId === null || openUid === null ? null : { id: openId, uid: openUid }, teams: teams.length }), [run, openId, openUid, teams.length]);
  const trail = trailOn(screen.trail, openUid);
  const listItems = useMemo(
    () => (held && teamId !== null ? listViewOf(teamTasks, held, teamId, now, query, folded, openId, foldedEpics) : []),
    [held, teamTasks, teamId, now, query, folded, openId, foldedEpics],
  );
  useRowWalk(surface, screen, listItems, openId, run);
  const teamName = (id: string) => teamNameIn(teams, id);
  const form = held && teamId !== null ? newTaskFormViewOf(roster, held, { id: teamId, name: teamName(teamId) }, screen.composeEpic, knownArtifacts) : null;
  /** What the task in the form could wait on, under the epic picked for it;
   * null when the board would not say: why it cannot be read stands in the
   * dialog's place then. */
  const newBlockers = useCallback(
    async (epic: string | null): Promise<readonly string[] | null> => {
      if (workspaceId === null || teamId === null) return null;
      try {
        return (await doors.newBlockers(workspaceId, teamId, epic)).answer;
      } catch (error: unknown) {
        if (!isNotRead(error)) access.warn(`tasks: what a new task of ${teamId} could wait on was not read — ${errorMessage(error)}`);
        return null;
      }
    },
    [access, doors, workspaceId, teamId],
  );

  /** The task `id` as the board on screen holds it. */
  const onBoard = (id: string) => (held ? taskByKey(held, id) : undefined);

  return {
    ladder,
    teams: teams.map((team) => ({ id: team.id, name: team.name })),
    teamId,
    /** A team chosen in the palette. One disbanded while the palette held
     * its row is no choice: what is on screen stays. */
    selectTeam: (id: string) => {
      if (teams.some((team) => team.id === id)) run({ type: "team", id });
    },
    /** The choice of the team whose board is shown, while it is open. */
    teamPick: choosingTeam && workspace && teamId !== null ? teamPick(workspace.name, teamId, teams, held) : null,
    openTeams: () => run({ type: "openLayer", task: null, layer: { kind: "team" } }),
    detail,
    /** The comment being written on the open task; null with none open. */
    commentDraft,
    openId,
    /** A row was clicked: opened, or put away when it was the open one. */
    select: (taskId: string) => run({ type: "row", id: taskId, open: focus }),
    /** A link on the open card was pressed: its task opens, and the card is
     * a step back from it. */
    follow: (taskId: string, place: TrailPlace) => {
      const to = onBoard(taskId)?.head;
      if (to && openUid !== null) run({ type: "follow", from: openUid, place, to: { id: to.id, uid: to.uid } });
    },
    /** Back and forward among the tasks so opened; null with no way. */
    trail: held ? trailViewOf(trail, held) : null,
    /** The link the open card is come back to by; null when it is not. */
    returnTo: held ? returnPlace(trail, held) : null,
    walk: (step: TrailStep) => {
      const target = trail && held ? trailTarget(trail, step, held) : null;
      if (target) run({ type: "walk", at: target.at, id: target.id });
    },
    close: () => run({ type: "close" }),
    // A drag in flight hears its Escape first: the drag manager's.
    escape: () => run({ type: "escape", detailOpen: detail !== null, layerOpen: layer !== null || formPick !== null || narrowing || choosingTeam }),
    drag: rowDrag.drag,
    inFlight: rowDrag.inFlight,
    hover,
    /** A row was pressed: it becomes a drag once the pointer travels. */
    pressRow: rowDrag.press,
    /** The pointer is over a status group, or over none. */
    hoverGroup: rowDrag.hover,
    listItems,
    /** A status group folded or unfolded; with no board held there is no
     * list, and nothing to fold. */
    fold: (status: TaskStatus) => {
      if (held && teamId !== null) boardFolds.onGroups(teamId, groupFoldsAfterOn(groups, status, held.facts.statuses));
    },
    foldEpic: (uid: string) => {
      if (held) boardFolds.onEpics(epicFoldsAfterOn(boardFolds.epics, uid, held));
    },
    folds,
    filters: queryToolbarView(query, teamLabels),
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
    setParent: (taskId: string, picked: string): Promise<boolean> => change(taskId, [{ kind: "parent", to: pickedOrNone(picked) }]),
    cancelCompose: () => run({ type: "cancelCompose" }),
    toggleCompose: () => run({ type: "toggleCompose" }),
    wide: wideView(screen, detail !== null),
    toggleWide: () => run({ type: "toggleWide", detailOpen: detail !== null }),
    /** What is open over the open task: a palette, a confirm, or nothing. */
    layer,
    openLayer: (taskId: string, opened: CardLayer) => run({ type: "openLayer", task: taskId, layer: opened }),
    /** The pick open over the new-task form, or null. */
    formPick,
    openFormPick: (pick: FormPick) => run({ type: "openLayer", task: null, layer: { kind: "form-pick", pick } }),
    /** The pick of what the list is narrowed to, while it is open. */
    filterPick: narrowing ? filterPick(query.label, teamLabels) : null,
    openFilter: () => run({ type: "openLayer", task: null, layer: { kind: "filter" } }),
    closeLayer: () => run({ type: "closeLayer" }),
    toggleActivity: () => run({ type: "toggleActivity" }),
    narrow: () => run({ type: "narrow" }),
    form,
    newBlockers,
    /** A capped field, measured by the board as it is typed. */
    measure: doors.measure,
    /** A label, as the board would keep it, as it is typed. */
    measureLabel: doors.measureLabel,
    error,
    /** How the board stands with its store, while it owes it anything. */
    unsaved: held ? savingBanner(held.saving) : null,
    /** The way out a database that cannot be used offers, or null. */
    restore: offer,
    /** The offer, asked to be confirmed; null until it is. */
    restoreConfirm: restoreConfirm(screen, offer),
    askRestore: () => run({ type: "askRestore" }),
    cancelRestore: () => run({ type: "cancelRestore" }),
    /** Confirmed: the backup or an empty database takes the place of the
     * one that cannot be used. The boards read it anew by themselves. */
    confirmRestore: () => {
      if (!run({ type: "confirmRestore" }).restore || !offer) return;
      const done = offer.choice.kind === "backup" ? doors.restoreBackup(offer.choice.at) : doors.startEmpty();
      done.then(
        () => setError(null),
        (refused: unknown) => setError(isStoreError(refused) ? storeErrorWords(refused) : errorMessage(refused)),
      );
    },
    move: (taskId: string, to: TaskStatus) => void change(taskId, [{ kind: "status", to }]),
    assign: (taskId: string, assignee: string): Promise<boolean> => change(taskId, [{ kind: "assign", assignee: assigneeOf(assignee) }]),
    setPriority: (taskId: string, to: TaskPriority) => void change(taskId, [{ kind: "priority", to }]),
    /** Resolves to whether the title was taken; the field opens again on
     * the typed one when not. */
    rename: (taskId: string, title: string): Promise<boolean> => change(taskId, [{ kind: "title", to: title }]),
    comment: (taskId: string, body: string) => change(taskId, [{ kind: "comment", body }]),
    attachArtifact: (taskId: string, slug: string): Promise<boolean> => change(taskId, [attachArtifact(slug)]),
    /** Link two tasks by a blocker link, `side` as the first stands on it:
     * the change goes to whichever of them waits (`blockerLink`). */
    link: (taskId: string, otherId: string, side: BlockerSide): Promise<boolean> => {
      const task = onBoard(taskId);
      const other = onBoard(otherId);
      if (!task || !other) return Promise.resolve(false);
      const { taskId: waiting, change: link } = blockerLink(task.head, other.head, side);
      return change(waiting, [link]);
    },
    unblock: (taskId: string, blockerId: string): Promise<boolean> => change(taskId, [removeBlocker(blockerId)]),
    addLabel: (taskId: string, label: string): Promise<boolean> => change(taskId, [addLabel(label)]),
    removeLabel: (taskId: string, label: string): Promise<boolean> => change(taskId, [removeLabel(label)]),
    detachArtifact: (taskId: string, slug: string): Promise<boolean> => change(taskId, [detachArtifact(slug)]),
    /** Open an attached artifact in the browser — the registry's own
     * ladder resolves the live address at the click. */
    openArtifact: (slug: string) => {
      if (workspaceId === null) return;
      void openArtifactAt(workspaceId, slug)
        .then(() => setError(null))
        .catch((e: unknown) => setError(errorMessage(e)));
    },
    /** Put a task's key on the clipboard, to be named to an agent. */
    copyId: (taskId: string) => {
      void writeText(taskId).then(
        () => setError(null),
        (e: unknown) => setError(errorMessage(e)),
      );
    },
    /** Confirmed: copy a task as a fresh one and open the copy — in the
     * panel as it stands (wide stays wide). One copy per press
     * (`useOneSend`). */
    duplicate: (taskId: string) => {
      run({ type: "closeLayer" });
      void sendCopy(() =>
        intend({ kind: "duplicate", id: taskId, uid: mintTaskUid() }, (applied) => {
          const made = applied.tasks[0]?.task;
          if (made) run({ type: "row", id: made.id, open: null });
        }),
      );
    },
    copying,
    /** Confirmed: hand a task to another team; once it has left this board,
     * the panel closes. */
    transfer: (taskId: string, toTeam: string) => {
      run({ type: "closeLayer" });
      const task = onBoard(taskId);
      if (!task) return;
      const teamsOfMove = {
        from: { id: task.head.teamId, name: teamName(task.head.teamId) },
        to: { id: toTeam, name: teamName(toTeam) },
      };
      void intend({ kind: "transfer", id: taskId, teams: teamsOfMove }, () => run({ type: "close" }));
    },
    /** The form's draft, put on the team on screen; the task made opens.
     * One task per press (`useOneSend`). */
    create: (draft: TaskDraft) => {
      if (!held || teamId === null) return;
      const task = { ...newTaskOf(draft, held.facts.underEpic), teamId };
      void sendNew(() =>
        intend({ kind: "create", task, uid: mintTaskUid() }, (applied) => {
          const made = applied.tasks[0]?.task;
          if (made) run({ type: "created", id: made.id });
        }),
      );
    },
    creating,
  };
}

export type BoardDialog = ReturnType<typeof useBoardDialog>;
