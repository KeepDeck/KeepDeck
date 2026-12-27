/**
 * The words the task surfaces share: what a status is called, how a
 * person is named, which hue a status wears. One home, so the list, the
 * detail and the team card cannot disagree.
 */
import { formatAge } from "../format";
import type { LogAuthor } from "../../ipc/generated/tasks/LogAuthor";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { Saving } from "../../ipc/generated/tasks/Saving";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { conditionWords, notSavedWords } from "./boardWords";
import type { Recovery, RestoreChoice } from "./boardReadModels";

/** Every status as the person reads it, in ladder order: the compiler asks
 * for each one, and the order the statuses are shown in is read from here. */
export const STATUS_LABEL: Record<TaskStatus, string> = {
  backlog: "Backlog",
  todo: "To do",
  "in-progress": "In progress",
  blocked: "Blocked",
  review: "Review",
  done: "Done",
  cancelled: "Cancelled",
};

/** The status ladder's four hues plus none — the SAME names status.css
 * paints panes and cards with, so a task in review wears the waiting hue
 * a pane waiting for the user wears. */
export type StatusTone = "working" | "waiting" | "failed" | "done" | "none";

export function statusTone(status: TaskStatus): StatusTone {
  switch (status) {
    case "in-progress":
      return "working";
    case "review":
      return "waiting";
    case "blocked":
      return "failed";
    case "done":
      return "done";
    case "backlog":
    case "todo":
    case "cancelled":
      return "none";
  }
}

/** A capped field's count under it, as the board measured what was typed:
 * what is kept of how much there may be (`37/120`), marked once past the
 * cap. The field itself takes any text: the count says it is too long, and
 * sending it is refused, rather than the field silently cutting what was
 * typed. */
export function measureCount(measure: Pick<Measure, "kept" | "cap">): { text: string; className: string } {
  return {
    text: `${measure.kept}/${measure.cap}`,
    className: measure.kept > measure.cap ? "tasks__count tasks__count--over" : "tasks__count",
  };
}

/** A count under a field the board has measured; none before its first
 * measure comes. */
export function measuredCount(measure: Pick<Measure, "kept" | "cap"> | null): { text: string; className: string } | null {
  return measure === null ? null : measureCount(measure);
}

/** The person, as they read of themselves. */
const YOU = "you";

/** A name as the person reads it: their own, the board's `person`, as
 * "you". */
export function shownName(name: string, person: string, team?: string): string {
  return name === person ? YOU : team === undefined ? name : `${name} · ${team}`;
}

export const NO_TEAM_LABEL = "No team";

/** Resolve ambiguous labels once per roster, before mapping the task rows. */
export function teamNamesIn(teams: readonly { id: string; name: string }[]) {
  const seen = new Set<string>();
  const repeated = new Set<string>();
  for (const { name } of teams) {
    if (seen.has(name)) repeated.add(name);
    seen.add(name);
  }
  const names = new Map(teams.map(({ id, name }) => [id, teamLabel(id, name, repeated.has(name))]));
  return (id: string | null) => id === null ? NO_TEAM_LABEL : names.get(id) ?? id;
}

function teamLabel(id: string, name: string, repeated: boolean): string {
  return repeated || name === NO_TEAM_LABEL ? `${name} (${id})` : name;
}

/** Name a real team by ID too when its name collides with another choice,
 * including the unassigned option added after the deck's teams are named. */
export function teamNameIn(teams: readonly { id: string; name: string }[], teamId: string | null): string {
  if (teamId === null) return NO_TEAM_LABEL;
  const name = teams.find((team) => team.id === teamId)?.name;
  if (name === undefined) return teamId;
  return teamLabel(teamId, name, teams.some((team) => team.id !== teamId && team.name === name));
}

/** Who made a change, as the person reads it: themselves as "you", a role
 * by its address. */
export function authorName(by: LogAuthor, teamName: (id: string) => string = (id) => id): string {
  if (by.kind === "system") return "KeepDeck";
  if (by.kind === "person") return YOU;
  return by.teamId === undefined ? by.address : `${by.address} · ${teamName(by.teamId)}`;
}

/** A priority as a dense list marks it: three bars, all of them lit or the
 * first alone, and the words for its tip and a reader. */
export interface PriorityMarkView {
  className: string;
  /** `High priority`. */
  label: string;
}

/** Normal is the silent default; only the ends of the scale are marked. */
export function priorityMark(priority: TaskPriority): PriorityMarkView | null {
  if (priority === "normal") return null;
  return { className: `tasks__priority tasks__priority--${priority}`, label: `${PRIORITY_LABEL[priority]} priority` };
}

export const PRIORITY_LABEL: Record<TaskPriority, string> = {
  high: "High",
  normal: "Normal",
  low: "Low",
};

/** One option a picker offers: the value it sends, the words it shows. */
export interface ChoiceView {
  value: string;
  label: string;
}

/** The priority picker's options, from the priorities the board has — the
 * ONE list both forms offer. */
export function priorityOptions(priorities: readonly TaskPriority[]): (ChoiceView & { value: TaskPriority })[] {
  return priorities.map((value) => ({ value, label: PRIORITY_LABEL[value] }));
}

/** What the dialog says over a board whose disk lags its memory. */
export function unsavedBanner(error: string): string {
  return `Changes not saved yet — ${error}. The board keeps them and retries on its own.`;
}

/** What a board that can be read but not written says: nothing the person
 * does now would be kept, so the dialog says so before they try. */
export function readOnlyBanner(reason: string): string {
  return `The board is read-only — ${reason}. Nothing can be changed until this is resolved.`;
}

/** What the dialog says over a board whose last write was refused for
 * good: nothing tries it again. */
export function stuckBanner(error: string): string {
  return `Changes not saved — ${error}. They stay unsaved until this is resolved.`;
}

/** The banner over a board, and how loud it is: neutral while the board
 * mends it by itself, an alarm when it takes the person. */
export interface SavingBanner {
  tone: "neutral" | "alarm";
  words: string;
}

/** The one banner over a board as its machine publishes how it stands with
 * its store: a store that takes no write says so first; then a write
 * refused, and whether the board tries it again; nothing while all is
 * saved, or while a write is on its way. */
export function savingBanner(saving: Saving): SavingBanner | null {
  if (saving.kind === "saved") return null;
  if (saving.store !== null) return { tone: "alarm", words: readOnlyBanner(conditionWords(saving.store)) };
  if (saving.fault === null) return null;
  const reason = notSavedWords(saving.fault);
  return saving.retrying ? { tone: "neutral", words: unsavedBanner(reason) } : { tone: "alarm", words: stuckBanner(reason) };
}

/** What a person who puts work on the board has to know: agents are not
 * told of it — whoever leads them hands `task` over, or starts the
 * `assignee` it was made for, themselves when they are the `runner` of the
 * board: later, while something holds the task (`waits`). */
export function boardTellsNoOne(task: string, assignee: string | null, runner: string | null, waits: boolean): string {
  const start = assignee === runner ? `start on ${task}` : `start ${assignee} on ${task}`;
  const next = assignee === null ? `hand ${task} over` : waits ? `${start} once it can start` : start;
  return `The board tells no one: ask the lead to ${next}`;
}
export const BOARD_TELLS_NO_ONE = boardTellsNoOne("it", null, null, false);

/** What an empty assignee is called wherever one is shown — the plain
 * word, not the board's internal "pool". */
export const POOL_LABEL = "unassigned";

/** The pick that leaves a task to whoever takes it. */
export const POOL_PICK = "";

/** An assignee as its field shows it. */
export function assigneeWords(assignee: string | null): string {
  return assignee ?? POOL_LABEL;
}

/** Who has a task, as a dense list says it. */
export interface HolderView {
  /** A dash for a task nobody has; null where the name stands. */
  mark: string | null;
  name: string;
}

export function holderOf(assignee: string | null, person: string): HolderView {
  return assignee === null ? { mark: "–", name: POOL_LABEL } : { mark: null, name: shownName(assignee, person) };
}

/** A task's fields, named once for every surface that edits them. */
export const FIELD_WORDS = {
  team: "Team",
  title: "Title",
  brief: "Brief",
  status: "Status",
  priority: "Priority",
  assignee: "Assignee",
  parent: "Parent",
  labels: "Labels",
  blockedBy: "Blocked by",
  artifacts: "Artifacts",
} as const;

/** The mark of a task that has others under it, on its row and its card. */
export const EPIC_CHIP = "EPIC";

/** What holds a task, in the same words on its row, its card and in a glance
 * at it. */
export const HOLD_WORDS = {
  waitsOn: "Waits on",
  /** Before the parent whose wait holds it. */
  waitsWith: "Waits with",
  whichWaitsOn: "which waits on",
  isBlocked: `which is ${STATUS_LABEL.blocked}`,
} as const;

/** What a folded group's heading says beside its number, quietly: how many of
 * its tasks something holds. */
export const GROUP_NOTE_WORDS = {
  held: (tasks: number) => (tasks === 1 ? "1 waits on another task" : `${tasks} wait on other tasks`),
} as const;

/** Where a task dropped on a group went, when its row is not seen there. */
export const DROP_ECHO_WORDS = {
  here: (task: string) => `${task} is here`,
} as const;

/** What the tree of tasks says and calls its controls. */
export const TREE_WORDS = {
  closed: (count: string) => `${count} closed`,
  loose: (count: string) => `${count} under no parent`,
  /** The chevron of a parent's row, by its key: open or shut is the control's
   * state. */
  fold: (id: string) => `Subtasks of ${id}`,
  down: (id: string) => `Show only ${id} and what is under it`,
  up: (title: string) => `Up to ${title}`,
  all: "All tasks",
  by: "Group tasks",
  byStatus: "By status",
  byParent: "By parent",
} as const;

/** What the open task's row says where it stands out of its place. */
export const OPEN_NOW = "open now";

/** What the list says over tasks that are under no other. */
export const NO_PARENT = "No parent";

/** The "none" of every pick of a parent. */
export const NO_PARENT_CHOICE: ChoiceView = { value: "", label: NO_PARENT };

/** The task another is under, as its field shows it. */
export function parentWords(parent: Pick<TaskHead, "id" | "title"> | null): string {
  return parent === null ? NO_PARENT_CHOICE.label : `${parent.id} · ${parent.title}`;
}

/** What several picked are, as their field shows them. */
export function pickedWords(names: readonly string[]): string {
  return names.length === 0 ? NONE : names.join(", ");
}

/** What stands where nothing is. */
export const NONE = "none";

/** What stands where something is still being read. */
export const LOADING = "Loading…";

/** What stands where the tasks of a picker were not read. */
export const NOT_READ = "The tasks could not be read. Close this and open it again.";

/** The new-task button's label — and how a hint that points at it names it. */
export const NEW_TASK_LABEL = "+ Task";

export function isStatus(word: string): word is TaskStatus {
  return word in STATUS_LABEL;
}

export function isPriority(word: string): word is TaskPriority {
  return word in PRIORITY_LABEL;
}

/** The order the list's status groups read in, top to bottom — and the
 * order every status list follows. Blocked stands first: it is what waits
 * on a person. Then the ladder in its own order: parked work, then what may
 * be started, and on — a status the ladder gains is a group here, as it
 * must have a label. */
export const BOARD_ORDER: readonly TaskStatus[] = ["blocked", ...Object.keys(STATUS_LABEL).filter(isStatus).filter((status) => status !== "blocked")];

/** A fold of a list: how many it hides, and the way back. */
export const FOLD_WORDS = { more: (hidden: number) => `${hidden} more`, less: "Show less" };

/** Where a move along the ladder leads: "to Review" — wherever one is
 * told. */
export function toStatusWords(status: TaskStatus): string {
  return `to ${STATUS_LABEL[status]}`;
}

/** A comment named by its number on the task: "comment 6". */
export function commentWords(n: number): string {
  return `comment ${n}`;
}

/** A status as it reads inside a sentence: "in progress". */
export function statusInSentence(status: TaskStatus): string {
  return STATUS_LABEL[status].toLowerCase();
}

/** How many of the open tasks under one a sentence names before it counts
 * the rest. */
export const OPEN_WORK_NAMED = 5;

/** The open work under a task as one phrase — `task-3 (to do), task-5 (in
 * progress) and 12 more` — each status as `said` names it. */
export function openWorkWords(open: readonly { id: string; status: TaskStatus }[], said: (status: TaskStatus) => string): string {
  const named = open.slice(0, OPEN_WORK_NAMED).map((task) => `${task.id} (${said(task.status)})`);
  const rest = open.length - named.length;
  return rest > 0 ? `${named.join(", ")} and ${rest} more` : named.join(", ");
}

/** The way out an unusable task database offers: its newest backup that
 * passes the check, or — with none — an empty database. Null when the
 * database is usable. */
export interface RestoreView {
  choice: RestoreChoice;
  label: string;
  title: string;
  message: string;
  confirm: string;
  cancel: string;
}

export function restoreView(recovery: Recovery | null, now: number): RestoreView | null {
  if (recovery === null) return null;
  const lost = recovery.kind === "damaged" ? "The damaged database is set aside, not deleted." : "The task database is missing.";
  const at = recovery.backups[0];
  if (at === undefined) {
    return {
      choice: { kind: "empty" },
      label: "Start a new task database",
      title: "Start a new task database?",
      message: `${lost} There is no backup to restore: a new database takes its place. Every board open in this session is written into it; any other board is not in it.`,
      confirm: "Start new",
      cancel: "Cancel",
    };
  }
  const age = formatAge(at, now);
  return {
    choice: { kind: "backup", at },
    label: `Restore the backup from ${age}`,
    title: "Restore the task database?",
    message: `${lost} The backup from ${age} takes its place, and every board open in this session is written over it. Changes made since then to boards not open now are lost.`,
    confirm: "Restore",
    cancel: "Cancel",
  };
}
