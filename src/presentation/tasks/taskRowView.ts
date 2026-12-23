import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { EpicTasks } from "../../ipc/generated/tasks/EpicTasks";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { MatchPiece } from "../../ipc/generated/tasks/MatchPiece";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskFacts } from "../../ipc/generated/tasks/TaskFacts";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { headsOf, taskByKey, type HeldBoard } from "./boardView";
import { agentOn } from "./holderView";
import { holdOf } from "./holdView";
import type { CardShown } from "./linksView";
import { placeWords } from "./foundView";
import type { Narrowing } from "./queryView";
import { taskAgeWords, type LastMoves, type TaskAge } from "./taskAgeWords";
import { isShown, teamSaidIn, type ShownTeam } from "./teamOnScreen";
import type { StatusBarPart } from "@keepdeck/ui-kit/StatusBar";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { BLOCKER_SIGN_HEAD, STATUS_LABEL, holderOf, priorityMark, statusInSentence, statusTone, type HolderView, type PriorityMarkView } from "./words";

/** Where a search found the task. A title renamed since the search answered is shown as it is now. */
export function rowFoundOf(hit: Match | undefined, title: string): RowFound | null {
  if (hit === undefined) return null;
  const inTitle = hit.title.length > 0;
  const marked = hit.title.map((piece) => piece.text).join("") === title;
  return {
    title: inTitle && marked ? hit.title : null,
    text: inTitle || hit.snippet === null ? null : { place: placeWords(hit.snippet.from), pieces: hit.snippet.pieces },
  };
}

/** One task as a list row says it, in columns: priority, status, id,
 * title, labels, what holds it, who has it, how long it has stood there. */
export interface TaskRowView {
  id: string;
  /** Its team: the one its holder's role is of. */
  teamId: string;
  /** That team's name, where the list has several; null in a team's own
   * list, and for a task under another, whose row says it. */
  team: string | null;
  title: string;
  status: TaskStatus;
  /** What the search found of it, while the list is narrowed by a text. */
  found: RowFound | null;
  priority: PriorityMarkView | null;
  /** The row's classes by the task alone — closed, cancelled — worn in the
   * list and in flight. */
  className: string;
  /** The task's labels, as words — no colour: colour is state. */
  labels: readonly string[];
  holder: HolderView;
  /** The role whose agent's dot stands before that name, or null. */
  agent: string | null;
  age: TaskAge;
  /** The status as a small ring, filled as far as the ladder has come. */
  ring: StatusRingProps;
  /** What holds it, in one sign however many the blockers; null for a task
   * nothing holds, as a closed one. Its card lists the resolved too. */
  blockerSign: BlockerSign | null;
  /** How far the tasks right under it have come; null with none. */
  progress: SubtasksProgress | null;
}

export interface RowFound {
  /** The title in pieces, the found words apart; null for none in it. */
  title: readonly MatchPiece[] | null;
  /** For a task its title does not say why it is here: where the words are,
   * and what stands around them. */
  text: { place: string; pieces: readonly MatchPiece[] } | null;
}

/** What a list says to its rows beyond the task and its board. */
export interface RowContext {
  query: Narrowing;
  lastMoves: LastMoves;
  /** The teams whose tasks it lists. */
  shown: readonly ShownTeam[];
}

/** How far the tasks right under one have come, as a count and a bar: done of
 * the work it counts (cancelled work is not counted). It is the one sign that
 * a task has others under it. */
export interface SubtasksProgress {
  /** `2/5`. */
  count: string;
  /** The bar: what is done, its share of the counted work, as the count
   * says it; nothing done, no part. */
  parts: StatusBarPart[];
  /** `2 of 5 tasks done — 1 review, 1 to do`, for a reader. */
  label: string;
  /** `2 of 5 done`, the card's line. */
  summary: string;
  /** `1 review, 1 to do`: where the rest stands, under the card's bar;
   * null with nothing left. */
  composition: string | null;
}

/** The order the open tasks under one are told in, counted over its bar and
 * listed on its card: what is under way first, the closest to done at the
 * head of it, and what is stuck before what is not begun. */
export const SUBTASKS_ORDER: readonly TaskStatus[] = ["review", "in-progress", "blocked", "todo", "backlog"];

/** That of one task, as the board publishes how its subtasks stand; null for
 * one that has none: the one place that says which has, and that adds up the
 * work it counts, done and open. The bar paints
 * what is done and nothing else; where the rest stands is said in words. */
export function progressOf({ epicTasks }: { epicTasks: Pick<EpicTasks, "counts" | "progress"> | null }): SubtasksProgress | null {
  if (epicTasks === null) return null;
  const { counts, progress: { done, open } } = epicTasks;
  const counted = done + open;
  const rest = SUBTASKS_ORDER.filter((status) => counts[status] > 0).map((status) => `${counts[status]} ${statusInSentence(status)}`);
  const composition = rest.length === 0 ? null : rest.join(", ");
  const head = `${done} of ${counted} tasks done`;
  return {
    count: `${done}/${counted}`,
    parts: done === 0 ? [] : [{ tone: "done", share: (done * 100) / counted }],
    label: composition === null ? head : `${head} — ${composition}`,
    summary: `${done} of ${counted} done`,
    composition,
  };
}

/** How far a task's own tasks have come, `2/5`, and that in words. */
export interface TaskCount {
  text: string;
  label: string;
}

/** The count of a task with tasks under it; null for one that has none. */
export function subtasksCountOf(facts: Pick<TaskFacts, "epicTasks">): TaskCount | null {
  const progress = progressOf(facts);
  return progress === null ? null : { text: progress.count, label: progress.label };
}

/** A blocker in the box of its sign: a press opens it. */
export interface BlockerRow {
  id: string;
  title: string;
  ring: StatusRingProps;
  holder: HolderView;
}

/** What holds a row's task, folded into one sign: the first blocker named,
 * the rest counted, every one listed in its box. */
export interface BlockerSign {
  /** The list the card of the row's own task shows once a press opened it. */
  shows: CardShown;
  /** `waits on task-1 +2`. */
  text: string;
  /** The box's heading. */
  head: string;
  rows: BlockerRow[];
  /** The box whole, for a reader. */
  label: string;
}

/** The sign of what holds a task; null with no blocker. */
function blockerSignOf(holding: readonly TaskHead[], { person }: Pick<BoardFacts, "person">): BlockerSign | null {
  const [first] = holding;
  if (first === undefined) return null;
  return {
    shows: { kind: "links", of: "waits" },
    text: `waits on ${first.id}${holding.length === 1 ? "" : ` +${holding.length - 1}`}`,
    head: BLOCKER_SIGN_HEAD,
    rows: holding.map(({ id, title, status, assignee }) => ({ id, title, ring: statusRing(status), holder: holderOf(assignee, person) })),
    label: `${BLOCKER_SIGN_HEAD}: ${holding.map(({ id, status }) => `${id} · ${statusInSentence(status)}`).join(", ")}`,
  };
}

/** How far along each status stands on the ladder, as a ring's fill. */
const LADDER_FILL: Record<TaskStatus, number> = {
  backlog: 0,
  todo: 0,
  blocked: 0,
  "in-progress": 50,
  review: 75,
  done: 100,
  cancelled: 100,
};

/** A status as the tracker's ring (ui-kit StatusRing): filled by its place
 * on the ladder, in the status hue `statusTone` names — cancelled a grey
 * disc, blocked barred. */
export function statusRing(status: TaskStatus): StatusRingProps {
  return {
    fill: LADDER_FILL[status],
    tone: statusTone(status),
    barred: status === "blocked",
    dashed: status === "backlog",
    label: STATUS_LABEL[status],
  };
}

/** A status's ring beside its own word — a heading, a picker's option:
 * the word names it, the ring only pictures. */
export function statusMark(status: TaskStatus): StatusRingProps {
  return { ...statusRing(status), decorative: true };
}

/** One task as a list row says it, over what the board publishes: its
 * blockers named by its facts, each found on `board` (one that is not is
 * neither named nor counted), and a parent's mark
 * from how its tasks stand. */
export function taskRowViewOf(view: TaskView, board: HeldBoard, now: number, { query, lastMoves, shown }: RowContext): TaskRowView {
  const task = view.head;
  const closed = !board.facts.open.includes(task.status);
  const over = view.facts.epic === null ? undefined : taskByKey(board, view.facts.epic);
  return {
    id: task.id,
    teamId: task.teamId,
    team: over && isShown(over, shown) ? null : teamSaidIn(shown, task.teamId),
    title: task.title,
    status: task.status,
    found: rowFoundOf(query.found?.get(task.id), task.title),
    priority: priorityMark(task.priority),
    className: ["tasks__row", closed && "tasks__row--closed", task.status === "cancelled" && "tasks__row--cancelled"].filter(Boolean).join(" "),
    labels: task.labels,
    holder: holderOf(task.assignee, board.facts.person),
    agent: agentOn(view, board.facts),
    age: taskAgeWords(task, lastMoves, now),
    ring: statusRing(task.status),
    blockerSign: blockerSignOf(headsOf(board, holdOf(board, view).waits), board.facts),
    progress: progressOf(view.facts),
  };
}
