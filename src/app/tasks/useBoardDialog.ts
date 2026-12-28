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
import type { ListPlace } from "@keepdeck/ui-kit/useListPlace";
import { useGlances } from "./useGlance";
import { useBoardFocus, useFocusCarried } from "./useBoardFocus";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { useArtifactOpener } from "../artifacts/useArtifactOpener";
import { mintTaskUid } from "../ids";
import { membersOf, teamsOf, type Workspace } from "../../domain/deck";
import { seatsOnTeam } from "../../domain/mail";
import type { WriteSource } from "../../domain/lifecycle";
import { writeText } from "../../ipc/clipboard";
import type { Asker } from "../../ipc/generated/shell/Asker";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { TaskChange } from "../../ipc/generated/tasks/TaskChange";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import {
  foundByKey,
  openedClosedOn,
  isQuery,
  narrows,
  nothingFoundOf,
  searchNotes,
  agentAmong,
  tellText,
  toHandOver,
  initialScreen,
  placeToOpen,
  focusOn,
  groupFoldsAfterOn,
  groupHostsOf,
  listName,
  listViewOf,
  parentFoldsAfter,
  topOn,
  topViewOf,
  treeHostsOf,
  treeViewOf,
  openRowOf,
  withOpenRow,
  newTaskFormViewOf,
  queryOn,
  queryToolbarView,
  layerOn,
  filterOpen,
  assigneeChoices,
  filterPick,
  type FilterChange,
  startingTeam,
  teamPick,
  newTaskTeamPick,
  newTaskBegunOn,
  formTeamOf,
  choiceKey,
  choiceOf,
  labelsOf,
  isShown,
  teamsShown,
  NOTHING_BEGUN,
  type NewTaskBegun,
  type SpotlightPlace,
  teamPickOpen,
  spotlightRow,
  spotlightText,
  isStep,
  foundActsPick,
  foundActsPicks,
  foundOn,
  foundPickOf,
  shownLayer,
  directValues,
  taskActs,
  spotlightView,
  layerOpen,
  linksOn,
  type SpotlightPick,
  type TasksKey,
  type TextAnswer,
  type BoardTarget,
  type ScreenAction,
  type ScreenOutcome,
  plannedAct,
  wantedPicks,
  LINK_LIST,
  LINK_PICK,
  textAfterMaking,
  NO_PARENT_CHOICE,
  type LinkAs,
  type MadeAs,
  formPickOn,
  restoreConfirm,
  restoreView,
  returnPlace,
  returnedTo,
  askedOf,
  listStays,
  holdOf,
  isHeld,
  rowInFlightOf,
  taskDetailViewOf,
  tasksLadderOf,
  teamOnScreen,
  teamNamesIn,
  NO_TEAM,
  teamKey,
  assignmentOf,
  trailWith,
  trailTarget,
  trailViewOf,
  viewOnScreen,
  wideView,
  type CardLayer,
  type CardField,
  type FormPick,
  type LinksChoice,
  type CardShown,
  type NotDone,
  type PaletteKind,
  type TaskFocus,
  type CardPlace,
  type TrailStep,
  type Touched,
  type Written,
} from "../../presentation/tasks";
import { recoveryOf, storeUnusable, type Recovery } from "../../presentation/tasks/boardReadModels";
import type { Store } from "../../ipc/generated/tasks/Store";
import { isNotRead, isStoreError } from "../../ipc/tasks";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { Matches } from "../../ipc/generated/tasks/Matches";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { StoreStatus } from "../../ipc/generated/tasks/StoreStatus";
import { heldBoard, taskByKey } from "../../presentation/tasks/boardView";
import { changeRequest, linkedTask, pickedChange } from "../../presentation/tasks/changes";
import { draftAfterCreate, draftOpened, emptyDraft, pickedOrNone, titleWriting, newTaskOf, type TaskDraft } from "../../presentation/tasks/formDraft";
import { savingBanner } from "../../presentation/tasks/words";
import { teamRoster } from "./boardCaller";
import type { PaletteRange } from "../../ipc/generated/tasks/PaletteRange";
import type { IntentGuard } from "../../ipc/generated/tasks/IntentGuard";
import { personIntent } from "./personIntent";
import type { BoardFeed } from "./boardFeed";
import type { BoardMemory } from "./boardMemory";
import {
  useActRefusal,
  useBoardPosture,
  useBoardScreen,
  useDropEcho,
  useRowDrag,
  useRowWalk,
  useWindowKeys,
  useTaskArtifacts,
  type BoardFolds,
} from "./boardDialogParts";
import { useOneSend } from "./useOneSend";
import type { PaneDoors } from "./tasksDoors";
import { useTasksEnableRefusal } from "./useTasksEnableStatus";
import { openTask, type OpenTask } from "./openTask";
import { useCountOpened, type RecentTasks } from "./useRecentTasks";
import { useTaskSearch } from "./useTaskSearch";

/** The boards' doors the dialog asks through. */
export interface BoardDoors {
  /** An intent, decided by the board of `source`'s workspace. */
  intent(source: WriteSource, asker: Asker, roster: string[], op: Op, guard?: IntentGuard): Promise<Asked>;
  /** What the page reads of task `id` on the board of `ws`; refused with a
   * `NotRead`. */
  task(ws: string, id: string, read: PageRead): Promise<Answered<PageAnswer>>;
  /** What a task made now under `parent` or none, could wait on;
   * refused with a `NotRead`. */
  newBlockers(ws: string, parent: string | null): Promise<Answered<string[]>>;
  /** A person's search of the tasks of `ws`, every team's; refused with a
   * `NotRead`. */
  search(ws: string, query: string): Promise<Answered<Matches>>;
  paletteSearch(ws: string, query: string, teams: Record<string, string>, range?: PaletteRange): Promise<Answered<Matches>>;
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
  /** Opens the boards unless they are open; how it ended is the enable
   * status's to say. */
  open(): Promise<void>;
  doors: BoardDoors;
  /** What is kept for the person while the dialog is closed. */
  memory: BoardMemory;
  warn(message: string): void;
}

/** An intent applied, as its answer says. */
type Applied = Extract<Asked, { kind: "applied" }>;

const notDone = (why: NotDone): Written => ({ ok: false, why });

/** An act on `field` of `taskId`'s card, or on the task whole. */
const onTask = (taskId: string, field: CardField | null): Touched => ({ act: "task", taskId, field });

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
  const { memory } = access;
  const read = access.doors.task;
  useEffect(() => {
    if (ws === null || uid === null || key.current === null) return;
    const places = memory.places(ws);
    let known = places.read(uid)?.mentions ?? null;
    const opened = openTask({ feed, task: read, warn }, ws, key.current, known);
    setOpen({ ws, uid, task: opened });
    const unsubscribe = opened.subscribe(() => {
      const read = opened.mentions();
      if (read?.kind === "read" && read !== known) places.keep(uid, { mentions: (known = read) });
      setRead((n) => n + 1);
    });
    return () => {
      unsubscribe();
      opened.close();
      setOpen((now) => (now?.task === opened ? null : now));
    };
  }, [feed, read, warn, memory, ws, uid]);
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
  panes: PaneDoors,
  now: number,
  /** The artifacts registry as this surface may read it — for the open
   * task's attachments. */
  artifactReads: ArtifactsRegistryReadPort,
  boardFolds: BoardFolds,
  recentTasks: RecentTasks,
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
  // Boards that did not open are tried again for the person who came to
  // see them.
  useEffect(() => void access.open(), [access]);
  // The dialog shows the workspace: the feed opens its board, now or once
  // the boards are open.
  useEffect(() => (workspaceId === null ? undefined : feed.watch(workspaceId)), [feed, workspaceId]);
  const enableRefusal = useTasksEnableRefusal();
  /** The way out a database that cannot be used offers, or null. */
  const offer = restoreView(useStoreRecovery(access), now);

  const deckTeams = workspace?.teams;
  /** The teams the deck has, by name: the same until one of them changes. */
  const teams = useMemo(() => {
    const all = teamsOf({ teams: deckTeams });
    const nameOf = teamNamesIn(all);
    return all.map(({ id }) => ({ id, name: nameOf(id) }));
  }, [deckTeams]);
  const teamIds = useMemo(() => teams.map((team) => team.id), [teams]);
  // Asked once, as the board opens: what it starts on, and the place
  // left there that the person comes back to.
  const [start] = useState(() => {
    const kept = workspaceId === null ? null : { last: access.memory.lastTeam(workspaceId).read(), left: access.memory.leftPlace(workspaceId).read(), trail: access.memory.trail(workspaceId).read(), treeTop: access.memory.treeTop(workspaceId).read() };
    const team = startingTeam({ ...openedOn, last: kept?.last ?? null }, workspaceId, teamIds);
    return { team, place: placeToOpen(kept?.left ?? null, { target: openedOn.target, focus: dialogFocus }, workspaceId, team), kept: { trail: kept?.trail ?? null, treeTop: kept?.treeTop ?? null } };
  });
  const { screen, run: step, onScreen } = useBoardScreen(() => initialScreen(start.team, start.place, start.kept), focusHere, onClose);
  // Its task is the router's to hold, given before the board is first seen;
  // and the place is gone back to once.
  const arrives = useRef(true);
  useLayoutEffect(() => {
    if (!arrives.current || workspaceId === null) return;
    arrives.current = false;
    access.memory.leftPlace(workspaceId).forget();
    if (start.place !== null && start.place.taskId !== null) focusHere(start.place.taskId);
  }, [access, workspaceId, start, focusHere]);
  const keyboard = useBoardFocus(surface, focus ?? start.place?.taskId ?? null);
  const { note, owe } = keyboard;
  const run = useCallback(
    (action: ScreenAction): ScreenOutcome => {
      note(action);
      const outcome = step(action);
      owe(outcome.focusOn);
      if (workspaceId !== null) {
        if (outcome.state.trail !== null) access.memory.trail(workspaceId).keep(outcome.state.trail);
        // None is told too: all the tasks were asked for.
        access.memory.treeTop(workspaceId).keep(outcome.state.treeTop);
      }
      return outcome;
    },
    [step, note, owe, access, workspaceId],
  );
  const { chosenTeam, composing, hover } = screen;
  const knownArtifacts = useTaskArtifacts(artifactReads, workspaceId, focus ?? foundOn(screen)?.id ?? null, composing);
  const { sending: copying, send: sendCopy } = useOneSend();
  const { sending: transferring, send: sendTransfer } = useOneSend();
  const { sending: telling, send: sendTelling } = useOneSend();
  const openArtifactAt = useArtifactOpener();

  const held = heldBoard(view);
  // What is on screen follows the task the dialog is on, then the choice.
  const focused = held && focus !== null ? taskByKey(held, focus) : undefined;
  const choice = workspaceId === null ? null : teamOnScreen(teamIds, chosenTeam, focused?.head.teamId);
  const listKey = choiceKey(choice);
  /** The teams whose tasks are on screen. */
  const publishedTeams = held?.teams;
  const shown = useMemo(() => teamsShown(teams, listKey === null ? null : choiceOf(listKey, teamIds), publishedTeams), [teams, teamIds, listKey, publishedTeams]);
  // The deck persists folds by team ID and for All teams only.
  const [unassignedGroups, setUnassignedGroups] = useState<readonly string[]>();
  const posture = useBoardPosture(listKey === NO_TEAM.id && unassignedGroups
    ? { ...boardFolds, groups: { [NO_TEAM.id]: unassignedGroups } }
    : boardFolds, listKey);
  // The task they opened, by the router: a card gone while its board is read
  // again is not one put away.
  const { refusal, act, withdrawn, dismiss } = useActRefusal({ task: focus, team: listKey, composing });
  useEffect(
    () =>
      feed.listen((landed) => {
        if (landed.kind === "withdrawn" && landed.ws === workspaceId) withdrawn(landed.notices);
      }),
    [feed, workspaceId, withdrawn],
  );
  // Taken before anything the page shows can be acted on.
  useLayoutEffect(() => {
    onScreen.current = choice;
  });
  // Whatever brought it on screen, it is the one shown last.
  useEffect(() => {
    const last = listKey === null ? null : choiceOf(listKey, teamIds);
    if (workspaceId !== null && last !== null) access.memory.lastTeam(workspaceId).keep(last);
  }, [access, workspaceId, listKey, teamIds]);
  /** Where a role of the team `of` works, as the deck has it now. */
  const agentsOf = (of: string | null) => {
    const members = workspace && of !== null && teamIds.includes(of) ? membersOf(workspace, of) : [];
    return (role: string) => agentAmong(members, role);
  };
  const query = queryOn(screen, listKey);
  const searched = useTaskSearch(access, workspaceId, query.text, held);
  const narrowing = useMemo(() => ({ label: query.label, assignee: query.assignee, found: searched?.matches ? foundByKey(searched.matches) : null }), [query.label, query.assignee, searched]);
  const openedClosed = openedClosedOn(screen, listKey);
  // Narrowed, the list starts open whole, and what is shut in it is not kept.
  const narrowed = narrows(narrowing);
  const folded = narrowed ? screen.queryFolds : posture.folded;
  const { by, epics: foldedParents } = boardFolds;
  const treeFolds = useMemo(
    () => (narrowed ? { folded: screen.queryFolds, opened: null } : { folded: new Set(foldedParents), opened: openedClosed }),
    [narrowed, screen.queryFolds, foldedParents, openedClosed],
  );
  // The person's folds of either list, as one token.
  const folds = useMemo(
    () => ({ kept: posture.folded, parents: foldedParents, closed: openedClosed, turns: screen.queryFoldTurns }),
    [posture.folded, foldedParents, openedClosed, screen.queryFoldTurns],
  );
  /** The task the list `key` starts at. One narrowed is of all its tasks: what
   * was chosen waits until the query goes. The list on screen is narrowed once
   * its search is answered; another has no answer yet, so its query says. */
  const topOf = (key: string | null) => {
    if (held === null || by === "status") return null;
    return (key === listKey ? narrowed : isQuery(queryOn(screen, key))) ? null : topOn(screen, key, held);
  };
  const top = topOf(listKey);
  const listedAs = listKey === null ? null : listName(listKey, by, top?.head.uid ?? null);
  const listed = useMemo(() => (held ? Object.values(held.tasks).filter((task) => isShown(task, shown)) : []), [held, shown]);

  /** An intent asked as the person, from what they `touched`; what became of
   * it. Refused, or not decided, it is held until they move on. */
  const intend = useCallback(
    (touched: Touched, op: Op, then?: (applied: Applied) => void): Promise<Written> =>
      act(touched, async () => {
        if (!workspace || !view || !held) return notDone({ kind: "not-sent" });
        const target = op.kind !== "create" ? taskByKey(held, op.id)?.head : undefined;
        if (op.kind !== "create" && !target) return notDone({ kind: "not-sent" });
        const asked = await personIntent(access, workspace, op, { life: view.life, uid: target?.uid ?? null, teamId: target?.teamId ?? undefined });
        if (asked.kind !== "applied") return notDone(asked);
        then?.(asked);
        return { ok: true };
      }),
    [access, act, workspace, held, view],
  );
  /** Ask with the version and parent shown when this action was offered.
   * For reverse links the task being changed is the other end. */
  const change = useCallback(
    (id: string, field: CardField, asked: TaskChange, then?: (applied: Applied) => void, from = id) => {
      const request = held && changeRequest(held, id, asked);
      return request ? intend(onTask(from, field), request, then) : Promise.resolve(notDone({ kind: "not-sent" }));
    },
    [intend, held],
  );
  /** What an act asks of others than the board. What breaks there with no
   * code of its own is `broken`, and what it said is the log's. */
  const attempt = (touched: Touched, broken: NotDone, work: () => Promise<unknown>) =>
    void act(touched, async () => {
      try {
        await work();
        return { ok: true };
      } catch (thrown: unknown) {
        // Only the store answers in the store's codes.
        if (touched.act === "restore" && isStoreError(thrown)) return notDone({ kind: "store", error: thrown });
        access.warn(`tasks: ${broken.kind} — ${errorMessage(thrown)}`);
        return notDone(broken);
      }
    });

  const rowDrag = useRowDrag(
    {
      movesOf: (id) => {
        const task = viewOnScreen(held, id, shown);
        return task ? { from: task.head.status, targets: new Set(task.facts.moves) } : null;
      },
      inFlightOf: (drag) => rowInFlightOf(drag, held, shown, now, narrowing),
      move: (id, to) => {
        dropped.forget();
        void change(id, "status", { kind: "status", to }, ({ rev }) => dropped.landed({ id, to, rev }));
      },
    },
    run,
  );

  const ladder = tasksLadderOf({
    workspaceId,
    ownerUp: on,
    enableRefusal,
    view,
    refused,
    taskCount: listed.length,
  });

  const open = viewOnScreen(held, focus, shown);
  const openTeam = open?.head.teamId ?? null;
  const seats = useMemo(() => (workspace && openTeam !== null ? seatsOnTeam(workspace, openTeam) : []), [workspace, openTeam]);
  const opened = useOpenTask(access, workspaceId, open?.head ?? null);
  // Of the card alone: one the spotlight found shows no links.
  useEffect(() => opened?.readMentions(), [opened]);
  const cardOf = (task: TaskView, read: OpenTask | null, inTeam: readonly string[]) =>
    held &&
    taskDetailViewOf(
      task,
      {
        details: read?.details() ?? null,
        links: read?.links() ?? null,
        mentions: read?.mentions() ?? null,
        candidates: read?.candidates() ?? {},
        plan: read?.plan() ?? null,
        refused: read?.refused() ?? null,
      },
      held,
      inTeam,
      now,
      knownArtifacts,
      screen.activityOpen,
      teams,
      choice?.kind === "all",
      linksOn(screen, task.head.uid),
      recentTasks.uids,
    );
  const detail = open && workspace ? cardOf(open, opened, teamRoster(workspace, open.head.teamId)) : null;
  // One the spotlight found, changed without being opened.
  const foundLayer = foundOn(screen);
  const selected = held && foundLayer ? taskByKey(held, foundLayer.id) : undefined;
  const found = selected?.head.uid === screen.layer?.back?.row ? selected : undefined;
  useEffect(() => {
    if (held && foundLayer && !found) run({ type: "closeLayer" });
  }, [held, foundLayer, found, run]);
  const foundRead = useOpenTask(access, workspaceId, found?.head ?? null);
  const foundCard = found && workspace ? cardOf(found, foundRead, teamRoster(workspace, found.head.teamId)) : null;
  // Stable by identity between renders that change nothing it shows: the
  // windowed list anchors the reader's place on a CHANGE of its items.
  const openId = detail?.id ?? null;
  const openUid = open?.head.uid ?? null;
  const wide = wideView(screen, detail !== null, dialogFocus);
  // For an answer that comes late: what is open by then.
  const openNow = useRef(openId);
  useLayoutEffect(() => {
    openNow.current = openId;
  });
  const glances = useGlances(access, workspaceId, held, open?.head.teamId, teams, now);
  const listGlances = useGlances(access, workspaceId, held, undefined, teams, now);
  const { memory } = access;
  const commentDraft = useMemo(() => (workspaceId === null || openUid === null ? null : memory.comment(workspaceId, openUid)), [memory, workspaceId, openUid]);
  const layer = layerOn(screen, detail);
  // A confirm says what its act would do as the board stands, all the while.
  const planned = plannedAct(layer);
  useEffect(() => opened?.planFor(planned), [opened, planned]);
  // And a picker what it may take, only while it is up.
  const picking = wantedPicks(layer);
  useEffect(() => opened?.pickFor(picking), [opened, picking]);
  const foundShown = foundCard && foundLayer?.layer ? shownLayer(foundLayer.layer, foundCard) : null;
  // A palette retains its original rows and headings while open. Never
  // reuse them for another assignment, even if the same role exists there.
  // Search results can open the same pickers without opening the card.
  // The shared palette checks the assignment on its own task step.
  // Closing the entire layer here would discard work in its other section.
  const windowTask = foundLayer?.layer ? found : screen.layer?.task ? open : undefined;
  const windowUid = windowTask?.head.uid;
  const windowVersion = windowTask?.head.assignmentV;
  // Only interrupted link windows leave text behind. Keep it by uid for
  // this dialog, independent of the picker and its assignment-specific rows.
  const linkTexts = useRef(new Map<string, string>());
  const linking = (foundShown ?? layer)?.kind === "link";
  const linkDraft = useMemo(() => ({
    uid: windowUid,
    read: () => windowUid === undefined ? "" : linkTexts.current.get(windowUid) ?? "",
    keep(text: string) {
      if (windowUid === undefined) return;
      if (text === "") linkTexts.current.delete(windowUid);
      else linkTexts.current.set(windowUid, text);
    },
  }), [windowUid]);
  const previousWindow = useRef<{ uid: string; version: number; linking: boolean } | null>(null);
  useLayoutEffect(() => {
    const previous = previousWindow.current;
    if (previous?.linking && (!linking || previous.uid !== windowUid)) linkTexts.current.delete(previous.uid);
    previousWindow.current = windowUid !== undefined && windowVersion !== undefined ? { uid: windowUid, version: windowVersion, linking } : null;
    if (previous && previous.uid === windowUid && previous.version !== windowVersion && screen.layer?.layer.kind !== "session") {
      previousWindow.current = null;
      run({ type: "closeLayer" });
    }
  }, [windowUid, windowVersion, linking, screen.layer, run]);
  const foundPlanned = plannedAct(foundShown);
  useEffect(() => foundRead?.planFor(foundPlanned), [foundRead, foundPlanned]);
  const foundPicking = foundLayer?.layer === null ? foundActsPicks(openId) : wantedPicks(foundShown);
  useEffect(() => foundRead?.pickFor(foundPicking), [foundRead, foundPicking]);
  const formPick = formPickOn(screen);
  const filterPicked = filterOpen(screen);
  const choosingTeam = teamPickOpen(screen);
  const newTaskBegun = newTaskBegunOn(screen);
  const people = useMemo(() => (held && workspace ? assigneeChoices(held, shown, (id) => teamRoster(workspace, id)) : []), [held, shown, workspace]);
  const labels = useMemo(() => labelsOf(held, shown), [held, shown]);
  // A link, the board or the deck may change these by itself.
  useEffect(() => void run({ type: "shown", task: openId === null || openUid === null ? null : { id: openId, uid: openUid }, teams: teamIds }), [run, openId, openUid, teamIds]);
  const trail = trailWith(screen, openId === null || openUid === null ? null : { id: openId, uid: openUid });
  const returned = returnedTo(screen, openUid);
  // Told by the card and by the list as they stand, each for the task it is
  // drawn beside: one told late lands under its own task still.
  const places = useMemo(() => memory.places(workspaceId ?? ""), [memory, workspaceId]);
  const listItems = useMemo(() => {
    if (held === null || shown.length === 0) return [];
    const inTree = by === "parent";
    const items = inTree ? treeViewOf(listed, held, shown, now, narrowing, treeFolds, top, openId) : listViewOf(listed, held, shown, now, narrowing, folded, openId);
    if (open === null) return items;
    return withOpenRow(items, openRowOf(open, held, shown, now, narrowing, inTree), inTree ? treeHostsOf(open, held) : groupHostsOf(open, folded));
  }, [held, listed, shown, now, narrowing, by, treeFolds, top, folded, open, openId]);
  useRowWalk(surface, screen, listItems, openId, run);
  useCountOpened(recentTasks, openUid, held);
  const searchable = held !== null && choice !== null;
  const onWindowKey = useCallback(
    (key: TasksKey) => {
      if (key === "find") run({ type: "find" });
      else if (searchable) run({ type: "openLayer", task: null, layer: { kind: "spotlight", text: "" } });
    },
    [run, searchable],
  );
  useWindowKeys(surface, onWindowKey);
  // Under the form the task its card is left for is still the person's place.
  const placedAt = openId ?? screen.composeOver;
  const onTab = useFocusCarried(surface, keyboard, listItems, openId, { listedAs, task: placedAt, back: returned !== null });
  // Once for each time a task was asked for, when it is on screen: the
  // router's focus is a new one each time, for the same task too. A redraw or
  // a board read again asks for nothing, and closes no window. Before the
  // frame is painted, or a press on it would come first and be undone; and
  // after the keyboard is given for it, since a window this closes is still
  // over the board then, and what is owed to the card would be dropped.
  const answered = useRef<TaskFocus | null>(null);
  useLayoutEffect(() => {
    if (openId === null || answered.current === dialogFocus) return;
    answered.current = dialogFocus;
    run({ type: "named", id: openId, expanded: dialogFocus?.expanded });
  }, [run, openId, dialogFocus]);
  const dropped = useDropEcho(held, shown, listItems);
  const formTeam = formTeamOf(screen, shown);
  const formTeamId = formTeam ? assignmentOf(formTeam.id) : null;
  const form = held && workspace && formTeam ? newTaskFormViewOf(teamRoster(workspace, formTeamId), held, formTeam, knownArtifacts, teams) : null;
  // The task being written outlives the form: it goes with Create or Discard.
  const newTask = useMemo(() => memory.newTask(workspaceId ?? ""), [memory, workspaceId]);
  const written = useSyncExternalStore(newTask.subscribe, newTask.read);
  const creating = useSyncExternalStore(newTask.subscribe, newTask.sending);
  const empty = held ? emptyDraft(held.facts.defaultPriority) : null;
  const draft = written ?? empty;
  /** The form comes up on the draft kept, begun as the person said already,
   * for `team`. */
  const composeOn = (team: string, begun: NewTaskBegun) => {
    if (empty === null) return;
    newTask.change((now) => draftOpened(now, begun, empty, held && begun.parent ? taskByKey(held, begun.parent)?.head.assignmentV : undefined));
    run({ type: "compose", open: openId, team });
  };
  /** A new task: on the team of its parent, on the one on screen, or on the
   * form's that is up. Among all the teams it is chosen first; `back` leads
   * from that choice to the spotlight. */
  const compose = (begun: NewTaskBegun, back?: SpotlightPlace) => {
    const parentTeam = held && begun.parent !== null ? taskByKey(held, begun.parent)?.head.teamId : undefined;
    const team = parentTeam !== undefined ? teamKey(parentTeam) : shown.length === 1 || composing ? formTeam?.id ?? null : null;
    if (team !== null) composeOn(team, begun);
    else run({ type: "openLayer", task: null, layer: { kind: "new-task-team", begun }, back });
  };
  /** What the task in the form could wait on, under the parent picked for it;
   * null when the board would not say: why it cannot be read stands in the
   * dialog's place then. */
  const newBlockers = useCallback(
    async (parent: string | null): Promise<readonly string[] | null> => {
      if (workspaceId === null) return null;
      try {
        return (await doors.newBlockers(workspaceId, parent)).answer;
      } catch (error: unknown) {
        if (!isNotRead(error)) access.warn(`tasks: what a new task in ${workspaceId} could wait on was not read — ${errorMessage(error)}`);
        return null;
      }
    },
    [access, doors, workspaceId],
  );

  /** The task `id` as the board on screen holds it. */
  const onBoard = (id: string) => (held ? taskByKey(held, id) : undefined);

  /** A row of a pick on `taskId`'s card pressed, `chosen` as it stood, or
   * the × of what one put there (`pickedChange`). */
  const pick = (taskId: string, palette: PaletteKind, value: string, chosen: boolean, then?: () => void): Promise<Written> => {
    const asked = pickedChange(taskId, palette, value, chosen);
    return asked === null ? Promise.resolve(notDone({ kind: "not-sent" })) : change(asked.taskId, palette, asked.change, then, taskId);
  };
  /** The task `task` was linked with `id`: its card shows it, where it lists
   * such links. */
  const linked = (task: { id: string; uid: string }, as: LinkAs, id: string) => {
    const of = LINK_LIST[as];
    if (of !== null) run({ type: "linked", task, open: openNow.current, of, id });
  };
  /** Whether the search finds the task `id` for `text`; null when there is
   * no text, or no answer. */
  const searchFinds = async (text: string, id: string): Promise<boolean | null> => {
    if (workspaceId === null || text.trim() === "") return null;
    try {
      return foundByKey((await doors.search(workspaceId, text.trim())).answer).has(id);
    } catch (error: unknown) {
      access.warn(`tasks: whether a search finds ${id} was not answered — ${errorMessage(error)}`);
      return null;
    }
  };
  const managed = foundLayer?.layer === null && foundCard && found && view && screen.layer?.back
    ? {
        life: view.life, uid: found.head.uid, back: screen.layer.back, row: foundLayer.row ?? null,
        acts: foundActsPick(foundCard, foundRead?.candidates() ?? {}, openId),
        card: foundCard,
      }
    : null;
  const opensOn = managed?.back.text ?? spotlightText(screen);
  /** `layer` of the found task, opened by a `row` of its choice, still a step
   * from the spotlight. */
  const openOnFound = (id: string, layer: CardLayer, row?: string) => run({ type: "openLayer", task: null, layer: { kind: "found", id, layer, row }, back: screen.layer?.back });

  /** To an agent's pane: the board is left at this place, to come back to. */
  const rememberPlace = () => {
    if (workspaceId === null || choice === null) return;
    memory.leftPlace(workspaceId).keep({ shown: choice, teamId: teamKey(openTeam), taskId: openId, wide, query });
  };
  const goToPane = (paneId: string) => {
    if (workspaceId === null || choice === null) return;
    rememberPlace();
    panes.goTo(workspaceId, paneId);
  };
  return {
    ladder,
    teams,
    /** Whose tasks are on screen, and the word its list is kept by. */
    choice,
    listKey,
    /** A team, or all of them, chosen in the palette. One disbanded while the
     * palette held its row is no choice: what is on screen stays. */
    selectTeam: (key: string) => {
      const to = choiceOf(key, teamIds);
      if (to !== null) run({ type: "team", to });
    },
    /** The choice of whose board is shown, while it is open. */
    teamPick: choosingTeam && workspace && choice !== null ? teamPick(workspace.name, choice, teams, held) : null,
    /** The choice of the team a new task goes to, while it is open. */
    newTaskTeamPick: newTaskBegun && workspace ? newTaskTeamPick(workspace.name, teamsOf(workspace), held, openedOn.stageTeam) : null,
    pickNewTaskTeam: (id: string) => {
      if (newTaskBegun && (id === NO_TEAM.id || teamIds.includes(id))) composeOn(id, newTaskBegun);
    },
    openTeams: () => run({ type: "openLayer", task: null, layer: { kind: "team" } }),
    /** The spotlight, while it is open: what it offers for a text, and what a
     * pick there does. */
    spotlight:
      opensOn !== null && held && choice !== null && workspaceId !== null
        ? {
            workspaceId,
            stageTeam: openedOn.stageTeam,
            choice,
            managed,
            opensOn,
            startsOn: managed?.back.row ?? spotlightRow(screen),
            pages: managed?.back.pages ?? (screen.layer?.layer.kind === "spotlight" ? screen.layer.layer.pages : undefined),
            viewOf: (text: string, answer: TextAnswer | null, listAnswer: TextAnswer | null) =>
              spotlightView({
                text,
                board: held,
                shown,
                teams,
                recent: recentTasks.uids,
                openId,
                acts: detail ? taskActs(detail) : [],
                values: (of: string) => (detail ? directValues(detail, of) : []),
                query,
                people,
                labels: labels.length,
                writing: titleWriting(written),
                answer, listAnswer,
              }),
          }
        : null,
    openSpotlight: () => onWindowKey("spotlight"),
    pickInSpotlight: (picked: SpotlightPick) => {
      switch (picked.kind) {
        case "open":
          return void run({ type: "row", id: picked.id, open: null, from: "card" });
        case "only":
          return void run({ type: "filter", by: picked.by });
        case "list":
          return void run({ type: "text", text: picked.text, from: "spotlight" });
        case "compose":
          return compose(picked, picked.back);
        case "step":
          return void run({ type: "openLayer", ...picked.open });
        case "write":
          return void pick(picked.id, picked.field, picked.value, false);
        case "goOn":
          return compose(NOTHING_BEGUN);
      }
    },
    /** The task found that is changed without being opened, while it is: what
     * may be done with it, or the window open over it. */
    found: foundCard && {
      card: foundCard,
      layer: foundShown,
      agentAt: agentsOf(foundCard && found ? found.head.teamId : null),
      open: (id: string, layer: CardLayer) => void openOnFound(id, layer),
      pick: (value: string): Promise<Written> => {
        const picked = foundPickOf(foundCard, value);
        if (picked?.kind === "link" && openId !== null) return pick(foundCard.id, picked.side, openId, false);
        if (picked?.kind === "layer") openOnFound(foundCard.id, picked.layer, value);
        else if (picked?.kind === "open") run({ type: "row", id: foundCard.id, open: null, from: "card" });
        return Promise.resolve({ ok: true });
      },
    },
    /** Where a role works: of the form's team while it is up, else of the
     * open task's. */
    agentAt: agentsOf(composing ? formTeamId : openTeam),
    /** The same of a row's own team. */
    rowAgentAt: (role: string, team: string | null) => agentsOf(team)(role),
    goToPane,
    rememberPlace,
    /** The seats of the open task's team, for who runs its board. */
    seats,
    /** The task's number into the input line of `role`'s agent, then to its
     * pane; not taken there, the card stays and says so. */
    tell: (taskId: string, role: string, paneId: string) =>
      void sendTelling(() =>
        act(onTask(taskId, null), async () => {
          const took = await panes.typeInto(paneId, tellText(taskId)).catch((error: unknown) => {
            access.warn(`tasks: ${taskId} was not typed into ${paneId} — ${errorMessage(error)}`);
            return null;
          });
          if (took !== "taken") return notDone({ kind: "not-typed", to: role });
          goToPane(paneId);
          return { ok: true };
        }),
      ),
    telling,
    detail,
    /** The open task when it was just made here and nobody was told: who
     * it was made for. */
    handOver: held && open && open.head.teamId !== null && toHandOver(screen, open.head, held.facts) ? { assignee: open.head.assignee, waits: isHeld(holdOf(held, open)) } : null,
    /** The comment being written on the open task; null with none open. */
    commentDraft,
    openId,
    /** The task the list is brought to as this becomes another. */
    placedAt,
    /** The list stays where it is: the open task's name was pressed there. */
    listStays: listStays(screen, openId),
    /** A row was clicked: opened, or put away when it was the open one. */
    select: (taskId: string) => run({ type: "row", id: taskId, open: focus }),
    /** A task a row's sign tells of was pressed, or the sign, which `show`s
     * what holds the row's own: it opens, never put away. */
    openTask: (taskId: string, show?: CardShown) => {
      const task = onBoard(taskId)?.head;
      if (task) run({ type: "open", task: { id: task.id, uid: task.uid }, show });
    },
    /** What the open card was asked to show and has not yet, and its word
     * that it did. */
    asked: askedOf(screen, openUid),
    onCardShows: () => run({ type: "cardShows" }),
    /** A link on the open card was pressed: its task opens, at what the link
     * is to. */
    follow: (taskId: string, show?: CardShown) => {
      const to = onBoard(taskId)?.head;
      if (openId !== null && to) run({ type: "follow", from: openId, to: { id: to.id, uid: to.uid }, show });
    },
    /** What a task named on the open card is glanced at by, and one in the list. */
    glances,
    listGlances,
    /** A step to a task beside the open one, under the same parent: a step
     * of the walk, as one by the list's rows is. */
    stepTo: (taskId: string) => {
      if (onBoard(taskId)) run({ type: "row", id: taskId, open: null, from: "card", step: true });
    },
    /** Back and forward among the tasks opened, whichever way. */
    trail: held ? trailViewOf(trail, held) : null,
    /** Where the open task was left, when it is come back to. */
    returned,
    walk: (step: TrailStep) => {
      const target = trail && held ? trailTarget(trail, step, held) : null;
      const to = target && held?.tasks[target.uid]?.head;
      if (!target || !to) return;
      // The list it will stand beside: its own team's, when another's is shown.
      const key = choiceKey(teamOnScreen(teamIds, choice, to.teamId));
      run({ type: "walk", at: target.at, to: { id: to.id, uid: to.uid }, place: returnPlace(places.read(to.uid), key === null ? null : listName(key, by, topOf(key)?.head.uid ?? null), queryOn(screen, key)) });
    },
    /** Where the open card stands, and the list beside it. */
    onCardPlace: (card: CardPlace) => {
      if (openUid !== null) places.keep(openUid, { card });
    },
    onListPlace: (at: ListPlace) => {
      if (openUid !== null && listedAs !== null) places.keep(openUid, { list: { at, key: listedAs, query } });
      // It says so only once it is not on its way.
      if (returned?.list) run({ type: "listStands" });
    },
    close: () => run({ type: "close", open: openId }),
    // A drag in flight hears its Escape first: the drag manager's.
    escape: () => run({ type: "escape", open: openId, layerOpen: layerOpen(screen, detail, foundCard) }),
    drag: rowDrag.drag,
    inFlight: rowDrag.inFlight,
    hover,
    /** A row was pressed: it becomes a drag once the pointer travels. */
    pressRow: rowDrag.press,
    /** The pointer is over a status group, or over none. */
    hoverGroup: rowDrag.hover,
    listItems,
    /** The row owed the keyboard, until the list has given it. */
    rowFocus: keyboard.rowFocus,
    onRowFocused: keyboard.onRowFocused,
    /** Tab, between the open row and its card. */
    onTab,
    /** Where the row dropped last went, while its group's heading says so. */
    dropEcho: dropped.echo,
    /** A status group folded or unfolded; with no board held there is no
     * list, and nothing to fold. */
    fold: (status: TaskStatus) => {
      if (narrowed) run({ type: "queryFold", key: status });
      else if (held && listKey !== null) {
        const groups = groupFoldsAfterOn(posture.groups, status, held.facts.statuses);
        if (listKey === NO_TEAM.id) setUnassignedGroups(groups);
        else boardFolds.onGroups(listKey, groups);
      }
    },
    folds,
    /** What the list is grouped by, and the switch of it. */
    by,
    groupBy: boardFolds.onBy,
    /** What the list drawn is, among all that may stand in its place. */
    listedAs,
    /** The list by parent: its folds, and the task it starts at. */
    foldParent: (uid: string) => {
      if (narrowed) run({ type: "queryFold", key: uid });
      else if (held) boardFolds.onEpics(parentFoldsAfter(foldedParents, uid, held));
    },
    foldClosed: (key: string) => void run({ type: narrowed ? "queryFold" : "closedLine", key }),
    top: held && top ? topViewOf(top, held) : null,
    /** Down to the task `uid`, on whose row the keyboard is then. */
    startAt: (uid: string) => {
      const task = held?.tasks[uid];
      if (task) run({ type: "top", to: uid, row: task.head.id, hosts: [] });
    },
    /** Up to the task `uid`, or to all of them: the keyboard is on the row of
     * the one left. */
    goUp: (uid: string | null) => {
      if (held && top) run({ type: "top", to: uid, row: top.head.id, hosts: treeHostsOf(top, held) });
    },
    filters: queryToolbarView(query, labels, teams),
    nothingFound: nothingFoundOf(listed, narrowing, searched?.text ?? "", teams),
    /** What is typed in the search field, over this list. */
    searchText: query.text,
    search: (text: string) => run({ type: "text", text }),
    leaveSearch: () => run({ type: "leaveSearch" }),
    /** What the search says of its answer, over the list. */
    searchNotes: held && choice !== null ? searchNotes(searched, held, shown, teams) : [],
    clearQuery: () => run({ type: "clearQuery" }),
    /** A label clicked on a row narrows the view to it; clicking the one
     * that already does, or clearing its chip, widens it again. */
    pickLabel: (label: string) => run({ type: "label", label }),
    /** By the filters' own controls: their pick, and a chip taken off. */
    filterBy: (by: FilterChange) => run({ type: "filter", by }),
    composing,
    compose: () => compose(NOTHING_BEGUN),
    /** Discard: the form is put away, and what was typed goes. */
    discardDraft: () => {
      newTask.change(() => null);
      run({ type: "leaveCompose" });
    },
    /** The + Task button: the form comes up, or is put away as it stands. */
    toggleCompose: () => (composing ? void run({ type: "leaveCompose" }) : compose(NOTHING_BEGUN)),
    wide,
    toggleWide: () => run({ type: "toggleWide", detailOpen: detail !== null }),
    /** What is open over the open task: a palette, a confirm, or nothing. */
    layer,
    openLayer: (taskId: string, opened: CardLayer) => run({ type: "openLayer", task: taskId, layer: opened }),
    /** The pick open over the new-task form, or null. */
    formPick,
    openFormPick: (pick: FormPick) => run({ type: "openLayer", task: null, layer: { kind: "form-pick", pick } }),
    /** The pick of what the list is narrowed to, while it is open. */
    filterPick: filterPicked === undefined ? null : filterPick(query, people, labels, filterPicked),
    openFilter: () => run({ type: "openLayer", task: null, layer: { kind: "filter" } }),
    closeLayer: () => run({ type: "closeLayer" }),
    /** Back to the spotlight, from a window opened there; else null. */
    back: isStep(screen) ? () => void run({ type: "back" }) : null,
    toggleActivity: () => run({ type: "toggleActivity" }),
    /** A line of the open card's links was pressed: what is chosen now. */
    chooseLinks: (choice: LinksChoice) => {
      if (openUid === null) return;
      // Opened, the list is read anew: the board may have changed since.
      if (choice.tab === "mentions" && linksOn(screen, openUid).tab !== "mentions") opened?.readMentions();
      run({ type: "links", task: openUid, choice });
    },
    narrow: () => run({ type: "narrow" }),
    form,
    /** The task being written, as it is kept. */
    draft,
    changeDraft: (next: (now: TaskDraft) => TaskDraft) => {
      if (empty !== null) newTask.change((now) => next(now ?? empty));
    },
    newBlockers,
    /** A capped field, measured by the board as it is typed. */
    measure: doors.measure,
    /** A label, as the board would keep it, as it is typed. */
    measureLabel: doors.measureLabel,
    /** The act refused last, and its ×. */
    refusal,
    dismissRefusal: dismiss,
    /** How the board stands with its store, while it owes it anything. */
    saving: held ? savingBanner(held.saving) : null,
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
      const { choice } = offer;
      attempt({ act: "restore", taskId: null, field: null }, { kind: "restore-failed" }, () =>
        choice.kind === "backup" ? doors.restoreBackup(choice.at) : doors.startEmpty(),
      );
    },
    move: (taskId: string, to: TaskStatus) => void change(taskId, "status", { kind: "status", to }),
    setPriority: (taskId: string, to: TaskPriority) => void change(taskId, "priority", { kind: "priority", to }),
    rename: (taskId: string, title: string) => change(taskId, "title", { kind: "title", to: title }),
    comment: (taskId: string, body: string) => change(taskId, "comment", { kind: "comment", body }),
    pick,
    /** Another kind of link, in the window open for it. */
    linkAs: (as: LinkAs) => void run({ type: "linkAs", as }),
    linkDraft,
    /** The task `taskId` linked with `to`, or taken out of its parent. */
    link: (taskId: string, as: LinkAs, to: string | null) => {
      const task = onBoard(taskId)?.head;
      void pick(taskId, LINK_PICK[as], to ?? NO_PARENT_CHOICE.value, false, () => {
        if (task && to !== null) linked(task, as, to);
      });
    },
    /** A new task linked with `taskId`, by the uid it takes: with no answer,
     * the board tells by it whether it was made. */
    makeLinked: (taskId: string, as: MadeAs, title: string): { uid: string; written: Promise<Written> } => {
      const uid = mintTaskUid();
      const task = onBoard(taskId)?.head;
      if (task === undefined) return { uid, written: Promise.resolve(notDone({ kind: "not-sent" })) };
      const written = intend(onTask(taskId, LINK_PICK[as]), linkedTask(task, as, title, uid), (applied) => {
        const made = applied.tasks[0]?.task;
        if (made) {
          // A successful write can arrive after reassignment closed its window.
          const text = linkTexts.current.get(task.uid);
          if (text !== undefined && textAfterMaking(text, title) === "") linkTexts.current.delete(task.uid);
          linked(task, as, made.id);
        }
      });
      return { uid, written };
    },
    /** Open an artifact attached to `taskId` in the browser — the registry's
     * own ladder resolves the live address at the click. */
    openArtifact: (taskId: string, slug: string) => {
      if (workspaceId === null) return;
      attempt(onTask(taskId, "artifact"), { kind: "artifact-not-opened" }, () => openArtifactAt(workspaceId, slug));
    },
    copyCode: writeText,
    /** Put a task's key on the clipboard, to be named to an agent. */
    copyId: (taskId: string) => attempt(onTask(taskId, null), { kind: "id-not-copied" }, () => writeText(taskId)),
    /** Confirmed: copy a task as a fresh one and open the copy — in the
     * panel as it stands (wide stays wide). One copy per press
     * (`useOneSend`). */
    duplicate: (taskId: string, expectedAssignmentV: number) => {
      if (!onBoard(taskId)) return;
      run({ type: "closeLayer" });
      void sendCopy(() =>
        intend(onTask(taskId, null), { kind: "duplicate", id: taskId, uid: mintTaskUid(), expectedAssignmentV }, (applied) => {
          const made = applied.tasks[0]?.task;
          if (made) run({ type: "row", id: made.id, open: null, from: "card" });
        }),
      );
    },
    copying,
    transferring,
    /** The version belongs to the confirmation the person saw. A success
     * dismisses only that window, leaving the task open. */
    transfer: (taskId: string, toTeam: string, expectedAssignmentV: number) => {
      const askedFrom = foundLayer?.id === taskId ? "found" : "card";
      void sendTransfer(() =>
        intend(onTask(taskId, "transfer"), { kind: "reassignTeam", id: taskId, to: assignmentOf(toTeam), expectedAssignmentV }, () => run({ type: "transferred", id: taskId, from: askedFrom, open: openNow.current })),
      );
    },
    /** The draft as the form shows it, put on the form's team. Made, what
     * was sent goes from the draft, and what was typed since stays. One task
     * per press, by the draft's own send. */
    create: () => {
      if (!held || !form || draft === null || empty === null) return;
      const { draft: asShown } = form.read(draft);
      const task = newTaskOf(asShown, formTeamId);
      void newTask.send(() =>
        intend({ act: "create", taskId: null, field: null }, { kind: "create", task, uid: mintTaskUid() }, (applied) => {
          newTask.change((now) => draftAfterCreate(now, draft, empty));
          const made = applied.tasks[0]?.task;
          if (!made) return;
          const parent = pickedOrNone(asShown.parent);
          run({ type: "created", id: made.id, assignee: made.assignee, parent, typedOn: newTask.read() !== null });
          void searchFinds(query.text, made.id).then((found) => {
            run({ type: "show", team: teamKey(made.teamId), task: { head: made }, searched: { text: query.text, found } });
            dropped.landed({ id: made.id, to: made.status, rev: applied.rev, always: parent !== null });
          });
        }),
      );
    },
    creating,
  };
}

export type BoardDialog = ReturnType<typeof useBoardDialog>;
