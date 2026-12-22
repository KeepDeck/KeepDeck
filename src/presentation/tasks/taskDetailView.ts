import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { Change } from "../../ipc/generated/tasks/Change";
import type { EpicTasks } from "../../ipc/generated/tasks/EpicTasks";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { LogChange } from "../../ipc/generated/tasks/LogChange";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { TaskComment } from "../../ipc/generated/tasks/TaskComment";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { headsOf, taskByKey, viewsOf, type HeldBoard } from "./boardView";
import { momentOf, type Moment } from "./moment";
import type { PaletteView } from "./palette";
import {
  NO_LABEL_TYPED,
  artifactPick,
  assigneePick,
  blockerPick,
  epicPick,
  epicTaskPick,
  labelPick,
  type PaletteKind,
  type TypedLabel,
} from "./picks";
import { byGroupThenQueue } from "./queryView";
import { notReadWords } from "./refusalWords";
import { taskRefOf, type TaskRefView } from "./taskRef";
import { blockerChipOf, epicMarkOf, statusMark, statusRing, type BlockerChip, type EpicMarkView } from "./taskRowView";
import {
  BOARD_ORDER,
  FIELD_WORDS,
  NONE,
  POOL_LABEL,
  STATUS_LABEL,
  EPIC_CHIP,
  LOADING,
  NO_EPIC_CHOICE,
  authorName,
  blockerLinkWords,
  assigneeWords,
  epicWords,
  openWorkWords,
  priorityOptions,
  shownName,
  type ChoiceView,
  statusTone,
  type StatusTone,
  statusInSentence,
} from "./words";

/** A status the person may pick — where the task stands, and every rung
 * the transition table lets them move it to from here. */
export interface StatusChoiceView extends ChoiceView {
  value: TaskStatus;
  tone: StatusTone;
  /** The status's ring beside the label. */
  ring: StatusRingProps;
  /** Shown and refused: an epic's close while its work is open, or a
   * reopening under a closed epic — the picker's note says why. */
  disabled: boolean;
}

/** Work's epic: where it stands, and whether there is another to choose.
 * Taking a task out is the × — `detach`, its name and its pick (none) —
 * never refused, so it stands whenever there is an epic to leave. */
export interface ParentPickerView {
  /** The epic it is under, or that it is under none. */
  words: string;
  /** Whether another epic may be picked; else the words stand alone. */
  picks: boolean;
  /** Where a closed epic stands ("Done"), said beside its words, which may
   * be cut; null while it is open. */
  closed: string | null;
  /** The way to the epic's own card; null under none. */
  open: { label: string; id: string } | null;
  detach: { label: string; to: string } | null;
}

/** An epic's tasks on its card: how far it has come, each task, and the
 * two ways to add one. */
export interface EpicSectionView {
  heading: string;
  /** `2 of 5 done`, and the bar's parts (`epicMarkOf`, the one owner). */
  progress: EpicMarkView;
  tasks: { id: string; title: string; ring: StatusRingProps; assignee: string; className: string }[];
  empty: string | null;
  /** Null while it is closed: a closed epic takes no open work. */
  addNew: string | null;
  /** Null when no task of the team could go under it now. */
  addExisting: string | null;
}

export interface TaskDetailView {
  id: string;
  /** Why the board would not be read for the task, said in the panel;
   * null while nothing is refused. */
  readRefusal: string | null;
  title: string;
  /** Struck through on a cancelled task, as on its row. */
  titleClassName: string;
  status: TaskStatus;
  priority: TaskPriority;
  /** `task-4 · by you` — the head's one line, after the status's ring. */
  meta: string;
  /** What it ends with: `updated`, or how it was closed and by whom —
   * `done by`, `lead,` — and when. Only a name may be cut. */
  stamp: { words: string; who: string | null; at: Moment };
  /** The status's ring in the head: alone there, it says the status. */
  statusRing: StatusRingProps;
  /** Whether the task's details are read: only then has the card a thread
   * — its rows are drawn, and a new comment is followed at its foot. A
   * thread that arrives in a card already open must not be: that card is
   * read from its start. */
  detailsRead: boolean;
  /** Said in the brief's place until the details are read; null once they
   * are, and when the board refused to read them (`readRefusal` says why). */
  loading: string | null;
  /** The brief; null while there is none to show — not read, or empty. */
  body: string | null;
  bodyEmpty: string | null;
  /** Who has it, as its field says it. */
  assignee: string;
  priorityOptions: (ChoiceView & { value: TaskPriority })[];
  /** What the status picker offers: where the task stands, then where the
   * PERSON may move it — the transition table's answer, in ladder order,
   * never a list spelled in markup. */
  statusOptions: StatusChoiceView[];
  /** Why an option is refused, said in the picker; null when none is. */
  statusNote: string | null;
  /** `EPIC` on an epic's head; null for work. */
  kindChip: string | null;
  /** Work's epic; null on an epic, which goes under none. */
  parent: ParentPickerView | null;
  /** An epic's tasks, or null for work. */
  epic: EpicSectionView | null;
  /** Each blocker with where it stands; a resolved one (done, cancelled,
   * gone) holds nothing and is struck through. */
  /** What it waits on, each a door to that task. A row's sign tells of the
   * same blockers without their titles. */
  blockers: (Omit<BlockerChip, "text"> & { title: string; ring: StatusRingProps; removeLabel: string })[];
  blockersEmpty: string | null;
  unblocks: { id: string; title: string }[];
  /** The picker the task opens, of each kind (`picks.ts`). Built when asked —
   * when one is open — not on every render of the panel. The labels' depends
   * on what is `typed` in it. */
  palette(kind: PaletteKind, typed?: TypedLabel): PaletteView;
  /** The task a text on the card names by `key`, or null for a key that
   * stays the text it is (`taskRefOf`). */
  refOf(key: string): TaskRefView | null;
  /** Whether a task could be added on each side — its row's + is offered
   * then, and the menu's item is not refused. */
  canAddBlocker: boolean;
  canAddDependant: boolean;
  /** Whether the Unblocks row is drawn: when something waits on it, or
   * something could be made to (its + is the way to add the first). */
  unblocksShown: boolean;
  /** The word for no task waiting on it, or null when some do. */
  unblocksEmpty: string | null;
  /** Where it was copied from, and the copies made of it — one row each,
   * only when there is something to say. A source no longer on the board
   * is said to be gone. */
  copies: CopyRow[];
  /** Attached artifacts, titled when the registry knows them; a slug the
   * registry no longer holds is still shown — the task said so. */
  artifacts: { slug: string; title: string; known: boolean; className: string; openTitle: string; detachLabel: string }[];
  /** The task's labels, each with the name of its × . */
  labels: { label: string; removeLabel: string }[];
  /** Whether any artifact is left to attach — the + is offered then. */
  canAttach: boolean;
  /** Said where nothing can be attached: artifacts are off or cannot be
   * read, or none is published and the task has none. Null while the chips
   * say it all, and before the registry answers. */
  attachEmpty: { text: string; title: string } | null;
  /** The task's menu (⋯): what else may be done with it, in order. */
  menu: { label: string; actions: TaskAction[] };
  /** Copying it: the confirm's words — a copy is one more task on the
   * board, never made by a stray click. */
  duplicate: { title: string; message: string; confirm: string; cancel: string };
  /** Handing it to another team: the teams it may go to, and the words of
   * its confirm. */
  transfer: {
    title: string;
    prompt: string;
    options: ChoiceView[];
    /** The team the picker opens on: the first it may go to, or none. */
    initial: string | null;
    confirm: (team: string) => string;
    move: string;
    cancel: string;
  };
  /** What was said, oldest first — the task's substance, always shown,
   * the composer under it (`commentItems`). */
  comments: CommentItem[];
  commentsEmpty: string | null;
  /** What was changed — the agents' stream of status, label and assignee
   * moves — under its heading, shut until opened (`changeLines`). */
  activity: { label: string; open: boolean };
  changes: FeedChange[];
  changesEmpty: string | null;
  }

export interface FeedChange {
  kind: "change";
  key: string;
  who: string;
  text: string;
  at: Moment;
}

/** An action the task's menu offers — the component binds each to its
 * intent. A refused one is shown, greyed, with why. */
/** Whether the menu's action is out of reach now: refused by the board, or
 * — a copy on its way — a second copy. */
export function menuActionDisabled(action: TaskAction, copying: boolean): boolean {
  return action.refusal !== null || (action.id === "duplicate" && copying);
}

export interface TaskAction {
  id: "copy-id" | "rename" | "blocked-by" | "blocks" | "duplicate" | "transfer";
  label: string;
  refusal: string | null;
}

export interface CommentItem {
  key: string;
  /** Its number on the task: it grows, and is never used again. */
  n: number;
  /** Written by the person at the screen. */
  mine: boolean;
  who: string;
  at: Moment;
  body: string;
}

/** Every word the panel says that is not the task's own — the component
 * maps these and spells nothing. */
export const TASK_DETAIL_WORDS = {
  panel: (id: string) => `Task ${id}`,
  /** The key itself onto the clipboard, to be named to an agent. */
  copyId: (id: string) => `Copy ${id}`,
  close: "Close",
  updated: "updated",
  /** Null for a task that was made closed: nobody closed it. */
  closedBy: (as: TaskStatus | null) => `${as === null ? "created" : statusInSentence(as)} by`,
  blockers: FIELD_WORDS.blockedBy,
  unblocks: "Unblocks",
  copiedFromLabel: "Copied from",
  copiesLabel: "Copies",
  copyGone: "a task no longer on the board",
  artifacts: FIELD_WORDS.artifacts,
  labels: FIELD_WORDS.labels,
  addLabel: "Add a label",
  comments: "Comments",
  commentsEmpty: "Nothing said yet",
  newComments: (count: number) => (count === 1 ? "1 new comment" : `${count} new comments`),
  activity: "Activity",
  changesEmpty: "Nothing changed yet",
  labelAdded: (label: string) => `added label ${label}`,
  copiedFrom: (id: string) => `copied from ${id}`,
  copiedTo: (id: string) => `copied to ${id}`,
  transferred: (from: string, to: string) => `moved from ${from} to ${to}`,
  rename: "Rename",
  renameField: "Task title",
  duplicate: "Duplicate",
  duplicateTitle: (id: string) => `Duplicate ${id}`,
  duplicateMessage: (where: string) =>
    `A new task with its brief, priority, labels and artifacts, under the same title, in ${where}, unassigned — without its comments or history.`,
  transfer: "Transfer",
  transferTitle: (id: string) => `Transfer ${id}`,
  transferPrompt: "To team",
  transferConfirm: (team: string, stops: string | null) =>
    `Move it to ${team}? It goes unassigned, back to To do.${stops ? ` ${stops}` : ""}`,
  transferStops: (status: string, holder: string | null) =>
    holder ? `It is ${status} with ${holder} — that work stops here.` : `It is ${status} — that stops here.`,
  transferMove: "Move",
  cancel: "Cancel",
  transferNoTeam: "No other team in this workspace",
  transferClosed: (status: string) => `A ${status} task stays where it is — duplicate it instead`,
  transferLinked: (links: string) => `Linked by blockers — ${links}; unlink first`,
  menu: (id: string) => `More for ${id}`,
  labelRemoved: (label: string) => `removed label ${label}`,
  briefEdited: (was: number, now: number) => `edited the brief (v${was} → v${now})`,
  briefEditedUnkept: "edited the brief (its earlier text was not kept)",
  detach: "Detach",
  none: NONE,
  addBlocker: "Add a blocker",
  addDependant: "Add a task that waits on this one",
  blockedByAction: "Blocked by…",
  blocksAction: "Blocks…",
  nothingToWaitOn: "No task on its team it could wait on",
  nothingWaitsOn: "No task on its team could wait on it",
  removeBlocker: (id: string) => `Stop waiting on ${id}`,
  openEpic: (id: string) => `Open the epic ${id}`,
  detachEpic: (id: string) => `Take out of the epic ${id}`,
  addArtifact: "Attach an artifact",
  openArtifact: "Open in the browser",
  artifactGone: "No longer published",
  noArtifacts: "Nothing published in this workspace yet",
  artifactsOff: "Artifacts are off",
  artifactsUnread: "Artifacts cannot be read",
  artifactsUnreadHint: "The artifacts dialog says why",
  artifactsOffHint: "Turn on Fleet artifacts in Settings → General",
  commentPlaceholder: "Add a comment — it stays with the task",
  comment: "Comment",
  epicTasks: "Tasks of the epic",
  epicEmpty: "No tasks under it yet",
  epicAddNew: "New task in the epic",
  epicAddExisting: "Add an existing task",
  epicWaits: (open: string) => `Done and Cancelled wait for the epic's tasks: ${open}`,
  epicClosed: (id: string) => `The epic ${id} is closed — reopen it first`,
  putUnder: (id: string) => `put under the epic ${id}`,
  movedUnder: (was: string, now: string) => `moved from the epic ${was} to ${now}`,
  takenOut: (id: string) => `taken out of the epic ${id}`,
} as const;

/** What a pick asks for among `options`: the one picked, or nothing when
 * it is where the task already stands — or is none the picker offers. */
function picked<T extends string>(current: T, value: string, options: readonly { value: T }[]): T | null {
  const option = options.find((one) => one.value === value);
  return option === undefined || option.value === current ? null : option.value;
}

/** What a pick in the status picker asks for: a move to a status it
 * offers, or nothing when the person picked where the task already stands. */
export function pickedStatus(current: TaskStatus, value: string, options: readonly { value: TaskStatus }[]): TaskStatus | null {
  return picked(current, value, options);
}

/** What a pick in the priority picker asks for: a priority it offers, or
 * nothing when it is the one the task has. */
export function pickedPriority(current: TaskPriority, value: string, options: readonly { value: TaskPriority }[]): TaskPriority | null {
  return picked(current, value, options);
}

/** The panel's classes: wide while the task fills the stage. */
export function taskDetailClassName(wide: boolean): string {
  return wide ? "tasks__detail tasks__detail--wide" : "tasks__detail";
}

/** How the head's line ends. A closed task says who closed it, from its
 * last move: a comment written since changes `updated`, not that. */
function stampOf(task: Pick<TaskHead, "status" | "updated" | "moved">, open: readonly TaskStatus[], now: number): TaskDetailView["stamp"] {
  if (open.includes(task.status)) return { words: TASK_DETAIL_WORDS.updated, who: null, at: momentOf(task.updated, now) };
  const { at, by, created } = task.moved;
  return { words: TASK_DETAIL_WORDS.closedBy(created ? null : task.status), who: `${authorName(by)},`, at: momentOf(at, now) };
}

/** An artifact as the registry lists it — the two facts a task needs. */
export interface ArtifactRef {
  id: string;
  title: string;
}

/** The workspace's artifacts registry as the page has it: switched off, its
 * answer not here yet, refused (another KeepDeck may hold the store), or
 * read. Only one that was read says what is published. */
export type ArtifactsRegistry = { kind: "off" | "reading" | "failed" } | { kind: "read"; artifacts: readonly ArtifactRef[] };

/** What the person has open of a task beyond its view: its details and what
 * it could be linked to, as the board answered (`openTask`) — none while not
 * read — and the tasks the board offered a picker. */
export interface OpenRead {
  details: TaskDetails | null;
  links: Links | null;
  /** Why the board would not be read for the task; null while it is. */
  refused: NotRead | null;
  /** The keys the board answered each open picker with. */
  candidates: Partial<Record<BlockerSide | "epic-task", readonly string[]>>;
}

/** The open task's panel over the board as its machine publishes it: the
 * task's view and its facts, what was read of it, and the board's facts. */
export function taskDetailViewOf(
  view: TaskView,
  read: OpenRead,
  board: HeldBoard,
  roster: readonly string[],
  now: number,
  registry: ArtifactsRegistry,
  /** The activity opened under its heading. */
  activityOpen: boolean,
  /** The workspace's live teams — where a transfer may go (the deck's). */
  teams: readonly { id: string; name: string }[],
): TaskDetailView {
  const { head: task, facts } = view;
  const { person } = board.facts;
  const heads = (keys: readonly string[]) => headsOf(board, keys);
  const others = teams.filter((team) => team.id !== task.teamId);
  // A move the family rule refuses is shown, greyed, with why — the only
  // rule that binds the person, so the only one the picker explains.
  const refusedMoves = new Map(facts.refusedMoves.map((move) => [move.to, move.refusal] as const));
  const statusOptions = BOARD_ORDER.filter((to) => to === task.status || facts.moves.includes(to) || refusedMoves.has(to)).map((to) => ({
    value: to,
    label: STATUS_LABEL[to],
    tone: statusTone(to),
    ring: statusMark(to),
    disabled: refusedMoves.has(to),
  }));
  const refused = BOARD_ORDER.map((to) => refusedMoves.get(to)).find((problem) => problem !== undefined) ?? null;
  const canAddBlocker = read.links?.canAddBlocker ?? false;
  const canAddDependant = read.links?.canAddDependant ?? false;
  const blockers = heads(facts.blockedBy);
  const unblocks = heads(facts.unblocks);
  const offered = (kind: BlockerSide | "epic-task") => {
    const keys = read.candidates[kind];
    return keys === undefined ? null : heads(keys);
  };
  const epic = facts.epic === null ? null : (taskByKey(board, facts.epic) ?? null);
  /** Whether the task `id` is under the open task's own epic. */
  const inEpic = (id: string) => facts.epic !== null && taskByKey(board, id)?.facts.epic === facts.epic;
  const source = facts.copiedFrom;
  const body = read.details?.body ?? null;
  const noBrief = body !== null && body.trim() === "";
  const comments = read.details?.comments ?? null;
  const log = read.details?.log ?? null;
  const artifacts = registry.kind === "read" ? registry.artifacts : [];
  const attachable = artifacts.filter((artifact) => !task.artifacts.includes(artifact.id));
  return {
    id: task.id,
    readRefusal: read.refused === null ? null : notReadWords(read.refused),
    title: task.title,
    titleClassName: `tasks__detail-title${task.status === "cancelled" ? " tasks__detail-title--cancelled" : ""} kd-selectable`,
    status: task.status,
    priority: task.priority,
    meta: `${task.id} · by ${shownName(task.author, person)}`,
    stamp: stampOf(task, board.facts.open, now),
    statusRing: statusRing(task.status),
    detailsRead: read.details !== null,
    loading: read.details === null && read.refused === null ? LOADING : null,
    body: noBrief ? null : body,
    bodyEmpty: noBrief ? "No brief — the title is all there is" : null,
    assignee: assigneeWords(task.assignee),
    priorityOptions: priorityOptions(board.facts.priorities),
    statusOptions,
    statusNote: refused === null ? null : familyNote(refused),
    kindChip: task.kind === "epic" ? EPIC_CHIP : null,
    parent: board.facts.underEpic.includes(task.kind)
      ? parentPicker(epic?.head ?? null, read.links?.epics ?? [], board.facts.open)
      : null,
    epic:
      task.kind === "epic" && facts.epicTasks !== null
        ? epicSection(headsUnder(board, task), facts.epicTasks, read.links?.admitsTask ?? false, person)
        : null,
    blockers: blockers.map((blocker) => {
      const { id, resolved, className } = blockerChipOf(blocker, board.facts.open);
      return { id, resolved, className, title: blocker.title, ring: statusRing(blocker.status), removeLabel: TASK_DETAIL_WORDS.removeBlocker(id) };
    }),
    blockersEmpty: blockers.length > 0 ? null : facts.issuable ? `${TASK_DETAIL_WORDS.none} — can start now` : TASK_DETAIL_WORDS.none,
    refOf: (key) => taskRefOf(key, task, board, teams),
    unblocks: unblocks.map((other) => ({ id: other.id, title: other.title })),
    copies: copyRows(source === null ? null : source.kind === "gone" ? "gone" : (heads([source.id])[0] ?? "gone"), heads(facts.copies)),
    palette: (kind, typed = NO_LABEL_TYPED) => {
      switch (kind) {
        case "label":
          return labelPick(task.id, task.labels, board.teams[task.teamId]?.labels ?? [], board.facts.caps.labels, typed);
        case "epic":
          return epicPick(task.id, epic, viewsOf(board, read.links?.epics ?? []), board, task.teamId);
        case "assignee":
          return assigneePick(task.id, task.assignee, roster, board, {
            id: task.teamId,
            name: teams.find((team) => team.id === task.teamId)?.name ?? task.teamId,
          });
        case "artifact":
          return artifactPick(task.id, task.artifacts, registry.kind === "read" ? registry.artifacts : null);
        case "epic-task":
          return epicTaskPick(task.id, { chosen: headsUnder(board, task), offered: offered(kind) }, person);
        case "blocked-by":
          return blockerPick(task.id, kind, { chosen: heads(facts.blockedBy), offered: offered(kind) }, inEpic, person);
        case "blocks":
          return blockerPick(task.id, kind, { chosen: unblocks, offered: offered(kind) }, inEpic, person);
      }
    },
    canAddBlocker,
    canAddDependant,
    unblocksShown: unblocks.length > 0 || canAddDependant,
    unblocksEmpty: unblocks.length === 0 ? TASK_DETAIL_WORDS.none : null,
    labels: task.labels.map((label) => ({ label, removeLabel: `Remove ${label}` })),
    artifacts: task.artifacts.map((slug) => {
      const known = artifacts.find((artifact) => artifact.id === slug);
      return {
        slug,
        title: known?.title ?? slug,
        known: known !== undefined,
        // Struck where it is gone; a registry not read does not know.
        className: registry.kind === "read" && known === undefined ? "tasks__link tasks__link--gone" : "tasks__link",
        openTitle: artifactTitle(registry.kind, slug, known),
        detachLabel: `${TASK_DETAIL_WORDS.detach} ${slug}`,
      };
    }),
    canAttach: attachable.length > 0,
    attachEmpty: attachEmptyOf(registry, task.artifacts),
    menu: {
      label: TASK_DETAIL_WORDS.menu(task.id),
      actions: [
        { id: "copy-id", label: TASK_DETAIL_WORDS.copyId(task.id), refusal: null },
        { id: "rename", label: TASK_DETAIL_WORDS.rename, refusal: null },
        {
          id: "blocked-by",
          label: TASK_DETAIL_WORDS.blockedByAction,
          refusal: canAddBlocker ? null : TASK_DETAIL_WORDS.nothingToWaitOn,
        },
        {
          id: "blocks",
          label: TASK_DETAIL_WORDS.blocksAction,
          refusal: canAddDependant ? null : TASK_DETAIL_WORDS.nothingWaitsOn,
        },
        { id: "duplicate", label: TASK_DETAIL_WORDS.duplicate, refusal: null },
        { id: "transfer", label: TASK_DETAIL_WORDS.transfer, refusal: transferRefusal(facts.transferRefusal, others.length) },
      ],
    },
    duplicate: {
      title: TASK_DETAIL_WORDS.duplicateTitle(task.id),
      message: TASK_DETAIL_WORDS.duplicateMessage(STATUS_LABEL[facts.copyLands]),
      confirm: TASK_DETAIL_WORDS.duplicate,
      cancel: TASK_DETAIL_WORDS.cancel,
    },
    transfer: {
      title: TASK_DETAIL_WORDS.transferTitle(task.id),
      prompt: TASK_DETAIL_WORDS.transferPrompt,
      options: others.map((team) => ({ value: team.id, label: team.name })),
      initial: others[0]?.id ?? null,
      confirm: (team: string) =>
        TASK_DETAIL_WORDS.transferConfirm(
          team,
          facts.transferStops.includes(task.id) ? TASK_DETAIL_WORDS.transferStops(statusInSentence(task.status), task.assignee) : null,
        ),
      move: TASK_DETAIL_WORDS.transferMove,
      cancel: TASK_DETAIL_WORDS.cancel,
    },
    comments: comments === null ? [] : commentItems(comments, now, person),
    commentsEmpty: comments !== null && comments.length === 0 ? TASK_DETAIL_WORDS.commentsEmpty : null,
    activity: { label: TASK_DETAIL_WORDS.activity, open: activityOpen },
    changes: log === null ? [] : changeLines(log, now),
    changesEmpty: log !== null && log.length === 0 ? TASK_DETAIL_WORDS.changesEmpty : null,
  };
}

/** A task as the panel names it: its key and title. */
type Named = Pick<TaskHead, "id" | "title">;

/** The tasks under `epic`, in the order the list draws them under it. */
function headsUnder(board: HeldBoard, epic: Pick<TaskHead, "id" | "teamId">): TaskHead[] {
  return Object.values(board.tasks)
    .filter((other) => other.facts.epic === epic.id)
    .sort(byGroupThenQueue(board.facts.open, board.teams[epic.teamId]?.queue ?? []))
    .map((other) => other.head);
}

/** The title a rename commits, or null when there is nothing to change:
 * the typed text trimmed — empty keeps the title (a task has no automatic
 * name to fall back to; the field's own rule, like Escape), and the title
 * the edit BEGAN with is no edit — so a rename left untouched never writes
 * back over a title an agent changed meanwhile. */
export function renamedTitle(from: string, typed: string): string | null {
  const title = typed.trim();
  return title === "" || title === from ? null : title;
}

/** The words for a move the family rule refused. */
function familyNote(problem: TaskRefusal): string | null {
  if (problem.kind === "epic-has-open-work") return TASK_DETAIL_WORDS.epicWaits(openWorkWords(problem.open));
  if (problem.kind === "closed-epic") return TASK_DETAIL_WORDS.epicClosed(problem.id);
  return null;
}

/** Work's epic field: where it stands, and whether it could go elsewhere.
 * With no other epic, leaving is the × beside it. */
function parentPicker(current: Pick<TaskHead, "id" | "title" | "status"> | null, elsewhere: readonly string[], open: readonly TaskStatus[]): ParentPickerView {
  return {
    words: epicWords(current),
    picks: elsewhere.length > 0,
    closed: current === null || open.includes(current.status) ? null : STATUS_LABEL[current.status],
    open: current ? { label: TASK_DETAIL_WORDS.openEpic(current.id), id: current.id } : null,
    detach: current ? { label: TASK_DETAIL_WORDS.detachEpic(current.id), to: NO_EPIC_CHOICE.value } : null,
  };
}

/** An epic's card section: its tasks, how they stand, whether it takes
 * open work, and whether some task could be put under it now (`admitsTask`,
 * what the board answered for it). */
function epicSection(
  tasks: readonly Pick<TaskHead, "id" | "title" | "status" | "assignee">[],
  standing: EpicTasks,
  admitsTask: boolean,
  person: string,
): EpicSectionView {
  return {
    heading: TASK_DETAIL_WORDS.epicTasks,
    progress: epicMarkOf(standing),
    tasks: tasks.map((task) => ({
      id: task.id,
      title: task.title,
      // Alone here, with no word beside it: the ring says the status.
      ring: statusRing(task.status),
      assignee: shownName(task.assignee ?? POOL_LABEL, person),
      className: `tasks__epic-task tasks__epic-task--${task.status}`,
    })),
    empty: tasks.length === 0 ? TASK_DETAIL_WORDS.epicEmpty : null,
    addNew: standing.admitsWork ? TASK_DETAIL_WORDS.epicAddNew : null,
    addExisting: admitsTask ? TASK_DETAIL_WORDS.epicAddExisting : null,
  };
}

/** An attached artifact's tooltip: what a press does or why there is none,
 * the whole title — the chip cuts it — and the slug, the durable half a
 * teammate is given. */
function artifactTitle(registry: ArtifactsRegistry["kind"], slug: string, known: ArtifactRef | undefined): string {
  if (known) return `${TASK_DETAIL_WORDS.openArtifact} — ${known.title === slug ? slug : `${known.title} (${slug})`}`;
  switch (registry) {
    case "off":
      return `${TASK_DETAIL_WORDS.artifactsOff} — ${slug}`;
    case "reading":
      return slug;
    case "failed":
      return `${TASK_DETAIL_WORDS.artifactsUnread} — ${slug}`;
    case "read":
      return `${TASK_DETAIL_WORDS.artifactGone} — ${slug}`;
  }
}

/** What stands where the + to attach one would. */
export function attachEmptyOf(registry: ArtifactsRegistry, attached: readonly string[]): TaskDetailView["attachEmpty"] {
  switch (registry.kind) {
    case "off":
      return { text: TASK_DETAIL_WORDS.artifactsOff, title: TASK_DETAIL_WORDS.artifactsOffHint };
    case "reading":
      return null;
    case "failed":
      return { text: TASK_DETAIL_WORDS.artifactsUnread, title: TASK_DETAIL_WORDS.artifactsUnreadHint };
    case "read":
      if (registry.artifacts.length > 0 || attached.length > 0) return null;
      return { text: TASK_DETAIL_WORDS.none, title: TASK_DETAIL_WORDS.noArtifacts };
  }
}

/** Why the person may not hand this task to another team now, in words —
 * the board's answer for the person, plus the one thing only the deck
 * knows: that there is another team to hand it to. */
function transferRefusal(problem: TaskRefusal | null, otherTeams: number): string | null {
  if (otherTeams === 0) return TASK_DETAIL_WORDS.transferNoTeam;
  if (problem === null) return null;
  if (problem.kind === "transfer-closed") return TASK_DETAIL_WORDS.transferClosed(statusInSentence(problem.status));
  if (problem.kind === "transfer-linked") {
    return TASK_DETAIL_WORDS.transferLinked(blockerLinkWords(problem).join(", "));
  }
  return null;
}

/** One row of a task's copy links: what it names, the tasks it links to
 * (each opens), and what to say of an end no longer on the board. */
export interface CopyRow {
  label: string;
  tasks: { id: string; title: string }[];
  gone: string | null;
}

/** A task's copy links as rows: its source, then its copies. */
function copyRows(source: Named | "gone" | null, copies: readonly Named[]): CopyRow[] {
  return [
    ...(source === null
      ? []
      : [
          {
            label: TASK_DETAIL_WORDS.copiedFromLabel,
            tasks: source === "gone" ? [] : [{ id: source.id, title: source.title }],
            gone: source === "gone" ? TASK_DETAIL_WORDS.copyGone : null,
          },
        ]),
    ...(copies.length === 0
      ? []
      : [
          {
            label: TASK_DETAIL_WORDS.copiesLabel,
            tasks: copies.map((copy) => ({ id: copy.id, title: copy.title })),
            gone: null,
          },
        ]),
  ];
}

/** What was said, oldest first (the order the board keeps). */
function commentItems(comments: readonly TaskComment[], now: number, person: string): CommentItem[] {
  return comments.map((comment) => ({
    key: `comment-${comment.n}`,
    n: comment.n,
    mine: comment.from === person,
    who: shownName(comment.from, person),
    at: momentOf(comment.at, now),
    body: comment.body,
  }));
}

/**
 * What was changed, oldest first, every entry — nothing folds: a fold hid
 * the very lines a reader opened the activity for.
 */
function changeLines(log: readonly LogChange[], now: number): FeedChange[] {
  // A change's key is what it is — its moment and field, counted among
  // its twins — never its place, so a line keeps its key whatever comes
  // before it.
  const seen = new Map<string, number>();
  return log.flatMap((entry) => {
    const { change } = entry;
    const base = `change-${entry.at}-${change.kind === "unread" ? change.field : change.kind}`;
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    const key = n === 0 ? base : `${base}-${n}`;
    return changeWords(change).map(({ text, suffix = "" }) => ({
      kind: "change",
      key: key + suffix,
      who: authorName(entry.by),
      text,
      at: momentOf(entry.at, now),
    }));
  });
}

/** What one change says in the timeline — usually one line. Labels say what
 * moved: a line per label put on or taken off ("added label ui"), told
 * apart by its suffix, never the two sets side by side. */
function changeWords(change: Change): { text: string; suffix?: string }[] {
  switch (change.kind) {
    case "labels": {
      const { was, now } = change;
      return [
        ...now.filter((label) => !was.includes(label)).map((label) => ({ text: TASK_DETAIL_WORDS.labelAdded(label), suffix: `+${label}` })),
        ...was.filter((label) => !now.includes(label)).map((label) => ({ text: TASK_DETAIL_WORDS.labelRemoved(label), suffix: `-${label}` })),
      ];
    }
    case "copiedFrom":
      return [{ text: TASK_DETAIL_WORDS.copiedFrom(change.id) }];
    case "copiedTo":
      return [{ text: TASK_DETAIL_WORDS.copiedTo(change.id) }];
    case "transferred":
      return [{ text: TASK_DETAIL_WORDS.transferred(change.from, change.to) }];
    case "parent":
      if (change.was === null) return [{ text: TASK_DETAIL_WORDS.putUnder(change.now ?? "—") }];
      if (change.now === null) return [{ text: TASK_DETAIL_WORDS.takenOut(change.was) }];
      return [{ text: TASK_DETAIL_WORDS.movedUnder(change.was, change.now) }];
    case "body": {
      // A brief edit from the first builds names no versions: its earlier
      // text was never kept.
      const { versions } = change;
      return [{ text: versions === null ? TASK_DETAIL_WORDS.briefEditedUnkept : TASK_DETAIL_WORDS.briefEdited(versions.was, versions.now) }];
    }
    case "blockedBy":
    case "artifacts":
      return [{ text: fromTo(change.kind, change.was.join(",") || null, change.now.join(",") || null) }];
    case "status":
    case "priority":
    case "assignee":
    case "title":
      return [{ text: fromTo(change.kind, change.was, change.now) }];
    case "unread":
      return [{ text: fromTo(change.field, change.was, change.now) }];
  }
}

/** A field's change by its two values, "—" where it held none. */
function fromTo(field: string, was: string | null, now: string | null): string {
  return `${field}: ${was ?? "—"} → ${now ?? "—"}`;
}
