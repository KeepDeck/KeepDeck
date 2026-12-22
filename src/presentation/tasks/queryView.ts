/**
 * What the tracker shows of a team's tasks, and in what order — ONE set
 * and ONE order for the list. A filter is a reading posture: held for the
 * dialog's life, never stored.
 */
import type { Match } from "../../ipc/generated/tasks/Match";
import type { TaskFacts } from "../../ipc/generated/tasks/TaskFacts";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { POOL_LABEL } from "./words";

/** Whose tasks a list is narrowed to: a role's, or with null nobody's. */
export interface AssigneeFilter {
  role: string | null;
}

export interface TaskQuery {
  /** Only the tasks carrying this label; null for any. */
  label: string | null;
  /** Only this one's tasks; null for anyone's. */
  assignee: AssigneeFilter | null;
  /** Only the tasks the search finds for it, as typed; empty for any. */
  text: string;
}

export const NO_QUERY: TaskQuery = { label: null, assignee: null, text: "" };

export function sameQuery(a: TaskQuery, b: TaskQuery): boolean {
  return a.label === b.label && a.assignee === b.assignee && a.text === b.text;
}

/** One of the query's filters set to a value, or with null taken off. */
export type FilterChange = Pick<TaskQuery, "label"> | Pick<TaskQuery, "assignee">;

/** What the query comes to on the board: its filters, and what the search
 * found for its text, by the task's key — null for no text, and until the
 * search answers: the list stands as it was. */
export interface Narrowing extends Omit<TaskQuery, "text"> {
  found: ReadonlyMap<string, Match> | null;
}

export const NOT_NARROWED: Narrowing = { label: null, assignee: null, found: null };

/** What of a task the filters ask about. */
export interface Filtered {
  head: Pick<TaskHead, "id" | "assignee"> & { labels: readonly string[] };
  facts: Pick<TaskFacts, "epicTasks">;
}

export function matchesQuery(task: Filtered, { label, assignee, found }: Narrowing): boolean {
  const { head } = task;
  return (label === null || head.labels.includes(label)) && (assignee === null || isOf(task, assignee.role)) && (found === null || found.has(head.id));
}

/** Whether the task is `role`'s, or with null nobody's. Nobody's is work free
 * to take: an epic with tasks under it is none, its tasks are. */
export function isOf({ head, facts }: Pick<Filtered, "facts"> & { head: Pick<TaskHead, "assignee"> }, role: string | null): boolean {
  if (head.assignee !== role) return false;
  return role !== null || facts.epicTasks === null || Object.values(facts.epicTasks.counts).every((count) => count === 0);
}

/**
 * The order within one status, as the board publishes it: open work in the
 * order of the board's `queue` (its keys, the next to hand out first),
 * closed work the last closed first, whatever was said or edited of it since.
 */
export function compareViewsInStatus(status: TaskStatus, open: readonly TaskStatus[], queue: readonly string[]): (a: TaskView, b: TaskView) => number {
  if (!open.includes(status)) return (a, b) => b.head.moved.at - a.head.moved.at || a.head.id.localeCompare(b.head.id);
  const rank = new Map(queue.map((key, at) => [key, at]));
  const at = (view: TaskView) => rank.get(view.head.id) ?? queue.length;
  return (a, b) => at(a) - at(b) || a.head.id.localeCompare(b.head.id);
}

/** The order of tasks of several statuses: by their status as `statuses` has
 * them, then as within one. */
export function byGroupThenQueue(statuses: readonly TaskStatus[], open: readonly TaskStatus[], queue: readonly string[]): (a: TaskView, b: TaskView) => number {
  const within = new Map(statuses.map((status) => [status, compareViewsInStatus(status, open, queue)]));
  return (a, b) => statuses.indexOf(a.head.status) - statuses.indexOf(b.head.status) || (within.get(a.head.status)?.(a, b) ?? 0);
}

/** Newest first, the way a history reads; the key breaks a tie. */
export function newestFirst(a: { updated: number; id: string }, b: { updated: number; id: string }): number {
  return b.updated - a.updated || a.id.localeCompare(b.id);
}

/** A task's labels as its row shows them: the one the list is narrowed to
 * first, where a narrow row still shows it. */
export function labelsUnder(labels: readonly string[], query: Narrowing): readonly string[] {
  const { label } = query;
  return label === null || !labels.includes(label) ? labels : [label, ...labels.filter((other) => other !== label)];
}

/** The query without each filter that hides `task`, just made; `found`:
 * whether the search finds it for `text`, null for no answer. A text typed
 * since is not the one answered, and stays. */
export function queryShowing(query: TaskQuery, task: Filtered, { text, found }: { text: string; found: boolean | null }): TaskQuery {
  const passes = (narrowing: Partial<Narrowing>) => matchesQuery(task, { ...NOT_NARROWED, ...narrowing });
  return {
    label: passes({ label: query.label }) ? query.label : null,
    assignee: passes({ assignee: query.assignee }) ? query.assignee : null,
    text: found === false && query.text === text ? "" : query.text,
  };
}

/** Whether the list leaves anything out. */
export function narrows({ label, assignee, found }: Narrowing): boolean {
  return label !== null || assignee !== null || found !== null;
}

/** Whether there is a query to clear, the search answered or not. */
export function isQuery({ label, assignee, text }: TaskQuery): boolean {
  return label !== null || assignee !== null || text !== "";
}

/** What is said when something narrows and no task of the team gets through,
 * not left as six zeros: the filters set, and the `text` whose answer
 * it is — the one typed since is not answered yet. Else null. */
export function nothingFoundOf(tasks: readonly Filtered[], query: Narrowing, text: string): string | null {
  if (!narrows(query) || tasks.some((task) => matchesQuery(task, query))) return null;
  return QUERY_WORDS.nothing(query.found === null ? null : text, query);
}

export const QUERY_WORDS = {
  nothing: (text: string | null, { label, assignee }: Pick<TaskQuery, "label" | "assignee">) =>
    [
      assignee === null ? "No task" : assignee.role === null ? `No ${POOL_LABEL} task` : `No task of ${assignee.role}`,
      text !== null && `matches “${text}”`,
      label !== null && `${text === null ? "has" : "with"} the label ${label}`,
    ]
      .filter(Boolean)
      .join(" "),
  /** Takes away all of it, the text and the filters. */
  clear: "Clear the filter",
  search: "Search this list",
  searchTip: "Search this list (⌘F)",
  add: "+ filter",
  /** The chip that narrows the view to a label, and clears it. */
  chip: (label: string) => `label: ${label} ✕`,
  /** The chip's name: what it shows first, then what a press does. */
  clearLabel: (label: string) => `label: ${label}, show every label`,
  /** The chip of the one whose tasks are shown, and its name. */
  assigneeChip: (who: string) => `assignee: ${who} ✕`,
  clearAssignee: (who: string) => `assignee: ${who}, show everyone's`,
  /** The labels a narrow row folds, behind their count. */
  moreLabels: (labels: readonly string[]) => `${labels.length} more ${labels.length === 1 ? "label" : "labels"}: ${labels.join(", ")}`,
  /** A label on a row, a press of which narrows the view to it. */
  pickLabel: (label: string) => `Filter by label ${label}`,
} as const;

export interface QueryToolbarView {
  /** The filters set, each a chip that takes it off: its text, its name,
   * and what a press asks for. A label is picked by clicking it on a row
   * too. */
  chips: { text: string; clear: string; off: FilterChange }[];
  /** The button that opens the pick of a filter: while there is one more to
   * set. */
  add: string | null;
}

/** The filters as the toolbar draws them, on a team with `labels`. */
export function queryToolbarView(query: TaskQuery, labels: readonly unknown[]): QueryToolbarView {
  const who = query.assignee?.role ?? POOL_LABEL;
  return {
    add: query.assignee === null || (query.label === null && labels.length > 0) ? QUERY_WORDS.add : null,
    chips: [
      ...(query.assignee === null ? [] : [{ text: QUERY_WORDS.assigneeChip(who), clear: QUERY_WORDS.clearAssignee(who), off: { assignee: null } }]),
      ...(query.label === null ? [] : [{ text: QUERY_WORDS.chip(query.label), clear: QUERY_WORDS.clearLabel(query.label), off: { label: null } }]),
    ],
  };
}

/** The query after a label is clicked: that label — or none, when it is
 * the one already narrowing the view. */
export function withLabel(query: TaskQuery, label: string): TaskQuery {
  return { ...query, label: label === query.label ? null : label };
}
