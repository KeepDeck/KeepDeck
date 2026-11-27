import { formatAge } from "../../domain/usage";
import {
  TASK_CAPS,
  TASK_PRIORITIES,
  USER_ACTOR,
  USER_NAME,
  blockerCandidates,
  hasBlockerCandidate,
  type BlockerSide,
  blockersOf,
  copiedFromOf,
  copiesOf,
  canHaveEpic,
  admitsOpenWork,
  epicCandidates,
  epicMoveProblem,
  epicOf,
  epicCounts,
  issuable,
  labelsOf,
  parentProblem,
  reachableStatuses,
  tasksOfEpic,
  tasksOfTeam,
  transferProblem,
  unblocks,
  type Task,
  type TaskBoard,
  type TaskPriority,
  type TaskStatus,
} from "../../domain/tasks";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { TaskComment } from "../../ipc/generated/tasks/TaskComment";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskLogEntry } from "../../ipc/generated/tasks/TaskLogEntry";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { taskByKey, type HeldBoard } from "./boardView";
import type { ReadLists } from "./boardWords";
import { notReadWords } from "./refusalWords";
import { blockerChip, blockerChipOf, epicMark, epicMarkOf, statusMark, type BlockerChip, type EpicMarkView } from "./taskRowView";
import {
  BOARD_ORDER,
  POOL_CHOICE,
  POOL_LABEL,
  STATUS_LABEL,
  EPIC_CHIP,
  NO_EPIC_CHOICE,
  blockerLinkWords,
  epicChoice,
  openWorkWords,
  priorityOptions,
  shownName,
  type ChoiceView,
  statusTone,
  type StatusTone,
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

/** Work's epic: where it stands and where it could go. The menu holds the
 * epic it is under (or No epic) and every epic it could go under; with
 * nowhere to go there is no menu, and `fixed` is the words shown instead.
 * Taking a task out is the × — `detach`, its name and its pick (none) —
 * never refused, so it stands whenever there is an epic to leave. */
export interface ParentPickerView {
  value: string;
  options: ChoiceView[];
  fixed: string | null;
  detach: { label: string; to: string } | null;
}

/** An epic's tasks on its card: how far it has come, each task, and the
 * two ways to add one. */
export interface EpicSectionView {
  heading: string;
  /** `2 of 5 done`, and the bar's parts (`epicMark`, the one owner). */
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
  status: TaskStatus;
  priority: TaskPriority;
  /** `task-4 · In progress · by you · updated 25m ago` — the head's one
   * line, after the status dot. */
  meta: string;
  /** The status's ring in the head. */
  statusRing: StatusRingProps;
  body: string;
  bodyEmpty: string | null;
  /** The pool first, then the roster — and the current assignee even off
   * the roster, so the control can show what the task says. */
  assignee: string;
  assigneeOptions: ChoiceView[];
  priorityOptions: (ChoiceView & { value: TaskPriority })[];
  /** What the status picker offers: where the task stands, then where the
   * PERSON may move it — the transition table's answer, in ladder order,
   * never a list spelled in markup. */
  statusOptions: StatusChoiceView[];
  /** Why an option is refused, said in the picker; null when none is. */
  statusNote: string | null;
  /** `EPIC` on an epic's head; null for work. */
  kindChip: string | null;
  /** Work's epic: the picker's value (`""` for none) and its options —
   * none, the epic it is under, and every epic it could go under. Null on
   * an epic, which goes under none. */
  parent: ParentPickerView | null;
  /** An epic's tasks, or null for work. */
  epic: EpicSectionView | null;
  /** Each blocker with where it stands; a resolved one (done, cancelled,
   * gone) holds nothing and is struck through. */
  blockers: (BlockerChip & { removeLabel: string })[];
  blockersEmpty: string | null;
  unblocks: { id: string; title: string }[];
  /** The picker the task opens, of each kind (`PaletteView`): what it may
   * wait on, what may wait on it, what may be attached. Built when asked —
   * when one is open — not on every render of the panel. */
  palette(kind: PaletteKind): PaletteView;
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
  artifacts: { slug: string; title: string; known: boolean; openTitle: string; detachLabel: string }[];
  /** The task's labels, each with the name of its × . */
  labels: { label: string; removeLabel: string }[];
  /** The team's other labels — what the add field offers first. Free text
   * is a label too: the vocabulary is whatever tasks carry. */
  labelOptions: string[];
  /** Null while another label fits; the words for why not when full. */
  labelsFull: string | null;
  /** Whether any artifact is left to attach — the + is offered then. */
  canAttach: boolean;
  /** Nothing published to attach: a one-word value, the reason in its
   * tooltip. Null when the workspace has artifacts. */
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
   * the composer under it (`commentsOf`). */
  comments: CommentItem[];
  commentsEmpty: string | null;
  /** What was changed — the agents' stream of status, label and assignee
   * moves — under its heading, shut until opened (`changesOf`). */
  activity: { label: string; open: boolean };
  changes: FeedChange[];
  changesEmpty: string | null;
  }

export interface FeedChange {
  kind: "change";
  key: string;
  who: string;
  text: string;
  age: string;
}

/** An action the task's menu offers — the component binds each to its
 * intent. A refused one is shown, greyed, with why. */
/** Whether the menu's action is out of reach now: refused by the board, or
 * — a copy on its way — a second copy. */
export function menuActionDisabled(action: TaskAction, copying: boolean): boolean {
  return action.refusal !== null || (action.id === "duplicate" && copying);
}

export interface TaskAction {
  id: "rename" | "blocked-by" | "blocks" | "duplicate" | "transfer";
  label: string;
  refusal: string | null;
}

/** What a task's pickers pick: a task it waits on, a task that waits on
 * it, an artifact to attach. */
export type PaletteKind = BlockerSide | "artifact" | "epic-task";

/** One palette, as the component maps it: its name, the prompt that says
 * what is picked, its sections of rows, and what it says when none match. */
export interface PaletteView {
  label: string;
  placeholder: string;
  empty: string;
  sections: { title: string; items: { value: string; label: string; hint: string; ring?: StatusRingProps }[] }[];
}

export interface CommentItem {
  key: string;
  who: string;
  age: string;
  body: string;
}

/** Every word the panel says that is not the task's own — the component
 * maps these and spells nothing. */
export const TASK_DETAIL_WORDS = {
  panel: (id: string) => `Task ${id}`,
  close: "Close",
  blockers: "Blocked by",
  unblocks: "Unblocks",
  copiedFromLabel: "Copied from",
  copiesLabel: "Copies",
  copyGone: "a task no longer on the board",
  artifacts: "Artifacts",
  labels: "Labels",
  addLabel: "Add a label",
  labelPrompt: "+ label",
  labelsFull: (max: number) => `${max} labels — take one off to add another`,
  comments: "Comments",
  commentsEmpty: "Nothing said yet",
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
  briefEdited: (was: string, now: string) => `edited the brief (v${was} → v${now})`,
  briefEditedUnkept: "edited the brief (its earlier text was not kept)",
  detach: "Detach",
  none: "none",
  addBlocker: "Add a blocker",
  addDependant: "Add a task that waits on this one",
  blockedByAction: "Blocked by…",
  blocksAction: "Blocks…",
  blockedByTitle: "Blocked by",
  blocksTitle: "Blocks",
  blockedByPrompt: (id: string) => `Find a task ${id} waits on…`,
  blocksPrompt: (id: string) => `Find a task that waits on ${id}…`,
  tasksSection: "Tasks",
  artifactsSection: "Artifacts",
  noTaskMatches: "No task matches — only the team's open tasks that keep the links free of cycles",
  noArtifactMatches: "No artifact matches",
  nothingToWaitOn: "No task on its team it could wait on",
  nothingWaitsOn: "No task on its team could wait on it",
  removeBlocker: (id: string) => `Stop waiting on ${id}`,
  detachEpic: (id: string) => `Take out of the epic ${id}`,
  attach: "Attach artifact",
  attachPrompt: "Find an artifact…",
  addArtifact: "Attach an artifact",
  commentPlaceholder: "Add a comment — it stays with the task",
  comment: "Comment",
  epicTasks: "Tasks of the epic",
  epicEmpty: "No tasks under it yet",
  epicAddNew: "New task in the epic",
  epicAddExisting: "Add an existing task",
  epicTaskTitle: "Add to the epic",
  epicTaskPrompt: (id: string) => `Find a task to put under ${id}…`,
  noEpicTaskMatches: "No task matches — only the team's work under no epic, open while the epic is",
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

/** An artifact as the registry lists it — the two facts a task needs. */
export interface ArtifactRef {
  id: string;
  title: string;
}

export function taskDetailView(
  task: Task,
  board: TaskBoard,
  roster: readonly string[],
  now: number,
  /** The workspace's artifacts, as the registry lists them; empty when the
   * feature is off or nothing is published. */
  artifacts: readonly ArtifactRef[] = [],
  /** The activity (`changesOf`) opened under its heading. */
  activityOpen = false,
  /** The workspace's live teams — where a transfer may go (the deck's). */
  teams: readonly { id: string; name: string }[] = [],
): TaskDetailView {
  const copiedFrom = copiedFromOf(task, board);
  return detailView(
    {
      task,
      readRefusal: null,
      body: task.body,
      comments: task.comments,
      log: task.log,
      person: USER_NAME,
      moves: new Set(reachableStatuses(task, USER_ACTOR, { board, roster, at: now })),
      refused: new Map(
        BOARD_ORDER.flatMap((to) => {
          const problem = to === task.status ? null : epicMoveProblem(task, to, board);
          return problem === null ? [] : [[to, problem] as const];
        }),
      ),
      priorities: TASK_PRIORITIES,
      epicPicker: canHaveEpic(task.kind) ? { current: epicOf(task, board), candidates: epicCandidates(task, board) } : null,
      epic:
        task.kind === "epic"
          ? {
              tasks: tasksOfEpic(task, board),
              mark: epicMark(epicCounts(task, board)),
              admitsWork: admitsOpenWork(task),
              admitsTask: epicTaskCandidates(task, board).length > 0,
            }
          : null,
      blockers: blockersOf(task, board).map(blockerChip),
      issuable: issuable(task, board),
      unblocks: unblocks(task, board),
      canAddBlocker: hasBlockerCandidate(task, board, "blocked-by"),
      canAddDependant: hasBlockerCandidate(task, board, "blocks"),
      copiedFrom: copiedFrom === "absent" ? "gone" : copiedFrom,
      copies: copiesOf(task, board),
      labelOptions: labelsOf({ tasks: tasksOfTeam(board, task.teamId) }),
      labelsMax: TASK_CAPS.labelsMax,
      transferProblem: transferProblem(task, USER_ACTOR, board),
      transferStops: task.status === "in-progress" || task.status === "blocked" || task.status === "review",
      candidates: (kind) => (kind === "epic-task" ? epicTaskCandidates(task, board) : blockerCandidates(task, board, kind)),
    },
    roster,
    now,
    artifacts,
    activityOpen,
    teams,
  );
}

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
  task: TaskView,
  read: OpenRead,
  board: HeldBoard,
  roster: readonly string[],
  now: number,
  artifacts: readonly ArtifactRef[],
  activityOpen: boolean,
  teams: readonly { id: string; name: string }[],
): TaskDetailView {
  const { head, facts } = task;
  const heads = (keys: readonly string[]) =>
    keys.flatMap((key) => {
      const found = taskByKey(board, key);
      return found ? [found.head] : [];
    });
  const source = facts.copiedFrom;
  const queue = board.teams[head.teamId]?.queue ?? [];
  const epicTasks = Object.values(board.tasks)
    .filter((other) => other.facts.epic === head.id)
    .map((other) => other.head)
    .sort((a, b) => rankIn(queue, a.id) - rankIn(queue, b.id));
  return detailView(
    {
      task: head,
      readRefusal: read.refused === null ? null : notReadWords(read.refused),
      body: read.details?.body ?? null,
      comments: read.details?.comments ?? null,
      log: read.details?.log ?? null,
      person: board.facts.person,
      moves: new Set(facts.moves),
      refused: new Map(facts.refusedMoves.map((move) => [move.to, move.refusal] as const)),
      priorities: board.facts.priorities,
      epicPicker: board.facts.underEpic.includes(head.kind)
        ? { current: facts.epic === null ? null : (heads([facts.epic])[0] ?? null), candidates: heads(read.links?.epics ?? []) }
        : null,
      epic:
        head.kind === "epic" && facts.epicTasks !== null
          ? { tasks: epicTasks, mark: epicMarkOf(facts.epicTasks), admitsWork: facts.epicTasks.admitsWork, admitsTask: read.links?.admitsTask ?? false }
          : null,
      blockers: heads(facts.blockedBy).map((blocker) => blockerChipOf(blocker, board.facts.open)),
      issuable: facts.issuable,
      unblocks: heads(facts.unblocks),
      canAddBlocker: read.links?.canAddBlocker ?? false,
      canAddDependant: read.links?.canAddDependant ?? false,
      copiedFrom: source === null ? null : source.kind === "gone" ? "gone" : (heads([source.id])[0] ?? "gone"),
      copies: heads(facts.copies),
      labelOptions: board.teams[head.teamId]?.labels ?? [],
      labelsMax: board.facts.caps.labels,
      transferProblem: facts.transferRefusal,
      transferStops: facts.transferStops.includes(head.id),
      candidates: (kind) => heads(read.candidates[kind] ?? []),
    },
    roster,
    now,
    artifacts,
    activityOpen,
    teams,
  );
}

/** Where `key` stands in `queue`; one it does not name stands after. */
function rankIn(queue: readonly string[], key: string): number {
  const at = queue.indexOf(key);
  return at === -1 ? queue.length : at;
}

/** A task as the panel names it: its key and title. */
type Named = Pick<TaskHead, "id" | "title">;

/** The board's refusal as the panel reads it. */
type PanelRefusal = ReadLists<TaskRefusal>;

/** What the panel says of a task, read off whichever board holds it: the
 * task's own fields and what the board knows around it. The panel is laid
 * out from these the one way (`detailView`). */
interface DetailFacts {
  task: Pick<TaskHead, "id" | "title" | "status" | "priority" | "assignee" | "author" | "updated" | "kind" | "teamId"> & {
    labels: readonly string[];
    artifacts: readonly string[];
  };
  /** Why the board would not be read for the task, in words; null while
   * nothing is refused. */
  readRefusal: string | null;
  /** Its brief, thread and log — null while they are not read. */
  body: string | null;
  comments: readonly TaskComment[] | null;
  log: readonly TaskLogEntry[] | null;
  /** The person, as this board names them. */
  person: string;
  /** Where the person may move it, and the moves the family rule refuses
   * them, with why. */
  moves: ReadonlySet<TaskStatus>;
  refused: ReadonlyMap<TaskStatus, PanelRefusal>;
  priorities: readonly TaskPriority[];
  /** Work's epic: the one it is under, and those it could go under; null
   * for a kind that goes under none. */
  epicPicker: { current: Named | null; candidates: readonly Named[] } | null;
  /** An epic's own: its tasks, how they stand, whether it takes open work,
   * and whether some task could be put under it now. */
  epic: { tasks: readonly EpicTask[]; mark: EpicMarkView; admitsWork: boolean; admitsTask: boolean } | null;
  blockers: readonly BlockerChip[];
  issuable: boolean;
  unblocks: readonly Named[];
  canAddBlocker: boolean;
  canAddDependant: boolean;
  /** Where it was copied from — "gone" for a source no longer on the board. */
  copiedFrom: Named | "gone" | null;
  copies: readonly Named[];
  /** The labels its team's tasks carry. */
  labelOptions: readonly string[];
  labelsMax: number;
  /** Why the person may not hand it to another team now. */
  transferProblem: PanelRefusal | null;
  /** Whether a handover stops its work under way. */
  transferStops: boolean;
  /** The tasks a picker of `kind` offers. */
  candidates(kind: BlockerSide | "epic-task"): readonly Pick<TaskHead, "id" | "title" | "status">[];
}

/** A task of an epic, as its card lists it. */
type EpicTask = Pick<TaskHead, "id" | "title" | "status" | "assignee">;

/** The panel, laid out from what the board says of the task. */
function detailView(
  facts: DetailFacts,
  roster: readonly string[],
  now: number,
  artifacts: readonly ArtifactRef[],
  activityOpen: boolean,
  teams: readonly { id: string; name: string }[],
): TaskDetailView {
  const { task, person } = facts;
  const others = teams.filter((team) => team.id !== task.teamId);
  // A move the family rule refuses is shown, greyed, with why — the only
  // rule that binds the person, so the only one the picker explains.
  const statusOptions = BOARD_ORDER.filter((to) => to === task.status || facts.moves.has(to) || facts.refused.has(to)).map((to) => ({
    value: to,
    label: STATUS_LABEL[to],
    tone: statusTone(to),
    ring: statusMark(to),
    disabled: facts.refused.has(to),
  }));
  const refused = BOARD_ORDER.map((to) => facts.refused.get(to)).find((problem) => problem !== undefined) ?? null;
  const assigneeValues = [...new Set([...roster, ...(task.assignee ? [task.assignee] : [])])];
  const { canAddBlocker, canAddDependant } = facts;
  const attachable = artifacts.filter((artifact) => !task.artifacts.includes(artifact.id));
  return {
    id: task.id,
    readRefusal: facts.readRefusal,
    title: task.title,
    status: task.status,
    priority: task.priority,
    meta: [task.id, STATUS_LABEL[task.status], `by ${shownName(task.author, person)}`, `updated ${formatAge(task.updated, now)}`].join(
      " · ",
    ),
    statusRing: statusMark(task.status),
    body: facts.body ?? "",
    bodyEmpty: facts.body !== null && facts.body.trim() === "" ? "No brief — the title is all there is" : null,
    assignee: task.assignee ?? "",
    assigneeOptions: [
      POOL_CHOICE,
      ...assigneeValues.map((role) => ({ value: role, label: role })),
    ],
    priorityOptions: priorityOptions(facts.priorities),
    statusOptions,
    statusNote: refused === null ? null : familyNote(refused),
    kindChip: task.kind === "epic" ? EPIC_CHIP : null,
    parent: facts.epicPicker === null ? null : parentPicker(facts.epicPicker),
    epic: facts.epic === null ? null : epicSection(facts.epic, person),
    blockers: facts.blockers.map((blocker) => ({
      ...blocker,
      removeLabel: TASK_DETAIL_WORDS.removeBlocker(blocker.id),
    })),
    blockersEmpty:
      facts.blockers.length > 0 ? null : task.status === "todo" && facts.issuable ? "none — can start now" : "none",
    unblocks: facts.unblocks.map((other) => ({ id: other.id, title: other.title })),
    copies: copyRows(facts.copiedFrom, facts.copies),
    palette: (kind) =>
      kind === "artifact"
        ? artifactPalette(attachable)
        : kind === "epic-task"
          ? epicTaskPalette(task, facts.candidates(kind))
          : taskPalette(task, facts.candidates(kind), kind),
    canAddBlocker,
    canAddDependant,
    unblocksShown: facts.unblocks.length > 0 || canAddDependant,
    unblocksEmpty: facts.unblocks.length === 0 ? TASK_DETAIL_WORDS.none : null,
    labels: task.labels.map((label) => ({ label, removeLabel: `Remove ${label}` })),
    labelOptions: facts.labelOptions.filter((label) => !task.labels.includes(label)),
    labelsFull: task.labels.length >= facts.labelsMax ? TASK_DETAIL_WORDS.labelsFull(facts.labelsMax) : null,
    artifacts: task.artifacts.map((slug) => {
      const known = artifacts.find((artifact) => artifact.id === slug);
      return {
        slug,
        title: known?.title ?? slug,
        known: known !== undefined,
        // What a press does, then the durable half a teammate is given.
        openTitle: `${known ? "Open in the browser" : "No longer published"} — ${slug}`,
        detachLabel: `${TASK_DETAIL_WORDS.detach} ${slug}`,
      };
    }),
    canAttach: attachable.length > 0,
    // With every published artifact attached, the chips say it all.
    attachEmpty:
      artifacts.length === 0
        ? { text: "none", title: "Nothing published in this workspace yet — agents attach with task.update artifacts=<id>" }
        : null,
    menu: {
      label: TASK_DETAIL_WORDS.menu(task.id),
      actions: [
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
        { id: "transfer", label: TASK_DETAIL_WORDS.transfer, refusal: transferRefusal(facts.transferProblem, others.length) },
      ],
    },
    duplicate: {
      title: TASK_DETAIL_WORDS.duplicateTitle(task.id),
      message: TASK_DETAIL_WORDS.duplicateMessage(task.status === "backlog" ? STATUS_LABEL.backlog : STATUS_LABEL.todo),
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
          facts.transferStops ? TASK_DETAIL_WORDS.transferStops(STATUS_LABEL[task.status].toLowerCase(), task.assignee) : null,
        ),
      move: TASK_DETAIL_WORDS.transferMove,
      cancel: TASK_DETAIL_WORDS.cancel,
    },
    comments: facts.comments === null ? [] : commentItems(facts.comments, now, person),
    commentsEmpty: facts.comments !== null && facts.comments.length === 0 ? TASK_DETAIL_WORDS.commentsEmpty : null,
    activity: { label: TASK_DETAIL_WORDS.activity, open: activityOpen },
    changes: facts.log === null ? [] : changeLines(facts.log, now, person),
    changesEmpty: facts.log !== null && facts.log.length === 0 ? TASK_DETAIL_WORDS.changesEmpty : null,
  };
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

/** A palette of tasks to link to `task` as `side` says: each by its key
 * and title, its status ring before it and its status after. */
function taskPalette(task: Pick<TaskHead, "id">, candidates: readonly Pick<TaskHead, "id" | "title" | "status">[], side: BlockerSide): PaletteView {
  const blockedBy = side === "blocked-by";
  return {
    label: blockedBy ? TASK_DETAIL_WORDS.blockedByTitle : TASK_DETAIL_WORDS.blocksTitle,
    placeholder: blockedBy ? TASK_DETAIL_WORDS.blockedByPrompt(task.id) : TASK_DETAIL_WORDS.blocksPrompt(task.id),
    empty: TASK_DETAIL_WORDS.noTaskMatches,
    sections: [
      {
        title: TASK_DETAIL_WORDS.tasksSection,
        items: candidates.map((other) => ({
          value: other.id,
          label: `${other.id}  ${other.title}`,
          hint: STATUS_LABEL[other.status],
          ring: statusMark(other.status),
        })),
      },
    ],
  };
}

/** The words for a move the family rule refused. */
function familyNote(problem: PanelRefusal): string | null {
  if (problem.kind === "epic-has-open-work") return TASK_DETAIL_WORDS.epicWaits(openWorkWords(problem.open));
  if (problem.kind === "closed-epic") return TASK_DETAIL_WORDS.epicClosed(problem.id);
  return null;
}

/** Work's epic picker: where it stands, then each epic it could go under
 * — the rule's own list; leaving is the ×, not a pick. */
function parentPicker(picker: NonNullable<DetailFacts["epicPicker"]>): ParentPickerView {
  const { current } = picker;
  const here = current ? epicChoice(current) : NO_EPIC_CHOICE;
  const elsewhere = picker.candidates.map(epicChoice);
  return {
    value: here.value,
    options: [here, ...elsewhere],
    fixed: elsewhere.length === 0 ? here.label : null,
    detach: current ? { label: TASK_DETAIL_WORDS.detachEpic(current.id), to: NO_EPIC_CHOICE.value } : null,
  };
}

/** The tasks of `epic`'s team that could be put under it now: work under
 * no epic that the family rule lets in. */
function epicTaskCandidates(epic: Task, board: TaskBoard): Task[] {
  return tasksOfTeam(board, epic.teamId).filter((task) => epicOf(task, board) === null && parentProblem(task, epic.id, board) === null);
}

function epicSection(epic: NonNullable<DetailFacts["epic"]>, person: string): EpicSectionView {
  const { tasks } = epic;
  return {
    heading: TASK_DETAIL_WORDS.epicTasks,
    progress: epic.mark,
    tasks: tasks.map((task) => ({
      id: task.id,
      title: task.title,
      ring: statusMark(task.status),
      assignee: shownName(task.assignee ?? POOL_LABEL, person),
      className: `tasks__epic-task tasks__epic-task--${task.status}`,
    })),
    empty: tasks.length === 0 ? TASK_DETAIL_WORDS.epicEmpty : null,
    addNew: epic.admitsWork ? TASK_DETAIL_WORDS.epicAddNew : null,
    addExisting: epic.admitsTask ? TASK_DETAIL_WORDS.epicAddExisting : null,
  };
}

/** The palette of tasks to put under an epic: each by its key and title,
 * its status ring before it and its status after. */
function epicTaskPalette(epic: Pick<TaskHead, "id">, candidates: readonly Pick<TaskHead, "id" | "title" | "status">[]): PaletteView {
  return {
    label: TASK_DETAIL_WORDS.epicTaskTitle,
    placeholder: TASK_DETAIL_WORDS.epicTaskPrompt(epic.id),
    empty: TASK_DETAIL_WORDS.noEpicTaskMatches,
    sections: [
      {
        title: TASK_DETAIL_WORDS.tasksSection,
        items: candidates.map((other) => ({
          value: other.id,
          label: `${other.id}  ${other.title}`,
          hint: STATUS_LABEL[other.status],
          ring: statusMark(other.status),
        })),
      },
    ],
  };
}

/** The palette of artifacts to attach: each by its title, its slug after. */
function artifactPalette(attachable: readonly ArtifactRef[]): PaletteView {
  return {
    label: TASK_DETAIL_WORDS.attach,
    placeholder: TASK_DETAIL_WORDS.attachPrompt,
    empty: TASK_DETAIL_WORDS.noArtifactMatches,
    sections: [
      {
        title: TASK_DETAIL_WORDS.artifactsSection,
        items: attachable.map((artifact) => ({ value: artifact.id, label: artifact.title, hint: artifact.id })),
      },
    ],
  };
}

/** Why the person may not hand this task to another team now, in words —
 * the board's answer for the person, plus the one thing only the deck
 * knows: that there is another team to hand it to. */
function transferRefusal(problem: PanelRefusal | null, otherTeams: number): string | null {
  if (otherTeams === 0) return TASK_DETAIL_WORDS.transferNoTeam;
  if (problem === null) return null;
  if (problem.kind === "transfer-closed") return TASK_DETAIL_WORDS.transferClosed(STATUS_LABEL[problem.status].toLowerCase());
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
export function commentsOf(task: Pick<Task, "comments">, now: number): CommentItem[] {
  return commentItems(task.comments, now, USER_NAME);
}

function commentItems(comments: readonly TaskComment[], now: number, person: string): CommentItem[] {
  return comments.map((comment) => ({
    key: `comment-${comment.n}`,
    who: shownName(comment.from, person),
    age: formatAge(comment.at, now),
    body: comment.body,
  }));
}

/**
 * What was changed, oldest first, every entry — nothing folds: a fold hid
 * the very lines a reader opened the activity for.
 */
export function changesOf(task: Pick<Task, "log">, now: number): FeedChange[] {
  return changeLines(task.log, now, USER_NAME);
}

function changeLines(log: readonly TaskLogEntry[], now: number, person: string): FeedChange[] {
  // A change's key is what it is — its moment and field, counted among
  // its twins — never its place, so a line keeps its key whatever comes
  // before it.
  const seen = new Map<string, number>();
  return log.flatMap((entry) => {
    const base = `change-${entry.at}-${entry.field}`;
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    return changeItems(entry, n === 0 ? base : `${base}-${n}`, now, person);
  });
}

/** What one log entry says in the timeline — usually one line. A labels
 * entry holds the set before and after; the timeline says what moved: a
 * line per label put on or taken off ("added label ui"), never the two
 * sets side by side. */
function changeItems(entry: TaskLogEntry, key: string, now: number, person: string): FeedChange[] {
  const line = (text: string, suffix = ""): FeedChange => ({
    kind: "change",
    key: key + suffix,
    who: shownName(entry.from, person),
    text,
    age: formatAge(entry.at, now),
  });
  if (entry.field === "labels") {
    const before = labelSet(entry.was);
    const after = labelSet(entry.now);
    return [
      ...after.filter((label) => !before.includes(label)).map((label) => line(TASK_DETAIL_WORDS.labelAdded(label), `+${label}`)),
      ...before.filter((label) => !after.includes(label)).map((label) => line(TASK_DETAIL_WORDS.labelRemoved(label), `-${label}`)),
    ];
  }
  if (entry.field === "copiedFrom") return [line(TASK_DETAIL_WORDS.copiedFrom(entry.now ?? "—"))];
  if (entry.field === "copiedTo") return [line(TASK_DETAIL_WORDS.copiedTo(entry.now ?? "—"))];
  if (entry.field === "transferred") return [line(TASK_DETAIL_WORDS.transferred(entry.was ?? "—", entry.now ?? "—"))];
  if (entry.field === "parent") {
    if (entry.was === null) return [line(TASK_DETAIL_WORDS.putUnder(entry.now ?? "—"))];
    if (entry.now === null) return [line(TASK_DETAIL_WORDS.takenOut(entry.was))];
    return [line(TASK_DETAIL_WORDS.movedUnder(entry.was, entry.now))];
  }
  if (entry.field === "body") {
    // A brief edit from the first builds names no versions: its earlier
    // text was never kept.
    return [line(entry.was === null && entry.now === null ? TASK_DETAIL_WORDS.briefEditedUnkept : TASK_DETAIL_WORDS.briefEdited(entry.was ?? "—", entry.now ?? "—"))];
  }
  return [line(`${entry.field}: ${entry.was ?? "—"} → ${entry.now ?? "—"}`)];
}

/** A logged label set ("a,b"; null for none) as its labels. */
function labelSet(joined: string | null): string[] {
  return joined === null ? [] : joined.split(",");
}
