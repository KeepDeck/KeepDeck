/**
 * What a glance at a task named elsewhere says — by a link of the open card,
 * by the heading of its work in the list: enough to know whether to go there. It is drawn at once from what the page holds; the
 * brief and the thread come with the task's details, once they are read.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { formatAge } from "../../domain/usage";
import { parentsOf, taskByKey, type HeldBoard } from "./boardView";
import { epicMarkOf, statusMark } from "./taskRowView";
import { STATUS_LABEL, assigneeWords, shownName, teamNameIn } from "./words";

export interface GlanceView {
  id: string;
  title: string;
  ring: StatusRingProps;
  status: string;
  /** With whom and how long it has stood so — and its team, when it is
   * another's than the task's it is glanced at from. */
  facts: string;
  /** Its parents, topmost first; null for one under nothing. */
  path: string | null;
  /** How far the tasks under it have come. */
  progress: string | null;
  /** What it waits on. */
  waits: string | null;
  labels: readonly string[];
  /** The start of its brief; null before it is read, and for none. */
  brief: string | null;
  /** The start of the last word said of it. */
  comment: { by: string; text: string } | null;
}

/** Where it is glanced at from. */
export interface GlanceFrom {
  /** The open task; null from the list, whose heading says the team. */
  open: Pick<TaskHead, "teamId"> | null;
  teams: readonly { id: string; name: string }[];
  now: number;
}

/** The task `key` at a glance; null for one the board does not hold. */
export function glanceViewOf(key: string, board: HeldBoard, details: TaskDetails | null, { open, teams, now }: GlanceFrom): GlanceView | null {
  const task = taskByKey(board, key);
  if (task === undefined) return null;
  const { head, facts } = task;
  const parents = parentsOf(board, task).map((parent) => parent.head.title);
  // As the card's own path: what is between the topmost and the nearest folds.
  const path = parents.length > 2 ? [parents[0], "…", parents[parents.length - 1]] : parents;
  const waits = board.facts.open.includes(head.status) ? facts.openBlockers : [];
  const said = details?.comments[details.comments.length - 1];
  return {
    id: head.id,
    title: head.title,
    ring: statusMark(head.status),
    status: STATUS_LABEL[head.status],
    facts: [
      shownName(assigneeWords(head.assignee), board.facts.person),
      formatAge(head.moved.at, now, "bare"),
      ...(open === null || head.teamId === open.teamId ? [] : [teamNameIn(teams, head.teamId)]),
    ].join(" · "),
    path: path.length === 0 ? null : path.join(" › "),
    progress: facts.epicTasks === null ? null : epicMarkOf(facts.epicTasks).summary,
    waits: waits.length === 0 ? null : `Waits on ${waits.join(", ")}`,
    labels: head.labels,
    brief: details === null ? null : startOf(details.body) || null,
    comment: said ? { by: shownName(said.from, board.facts.person), text: startOf(said.body) } : null,
  };
}

/** A glance takes this much of a text, and no more lines of it than these: a
 * list of short ones would fill the window. */
const START_CHARS = 300;
const START_LINES = 8;

/** The start of `text`, cut at a word. */
export function startOf(text: string): string {
  const whole = text.trim();
  const lines = whole.split("\n").slice(0, START_LINES).join("\n");
  if (lines.length <= START_CHARS) return lines.length === whole.length ? whole : `${lines.trimEnd()}…`;
  const cut = lines.slice(0, START_CHARS + 1);
  const word = cut.search(/\s\S*$/);
  // One run with no space in it is cut where it must be, never inside a letter.
  return `${(word > 0 ? cut.slice(0, word) : cut.slice(0, START_CHARS).replace(/[\uD800-\uDBFF]$/, "")).trimEnd()}…`;
}
