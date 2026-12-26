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
import { holdOf, type Hold } from "./holdView";
import type { CardShown } from "./linksView";
import { placeWords } from "./foundView";
import type { Narrowing } from "./queryView";
import { taskAgeWords, type LastMoves, type TaskAge } from "./taskAgeWords";
import { isShown, teamSaidIn, type ShownTeam } from "./teamOnScreen";
import type { StatusBarPart } from "@keepdeck/ui-kit/StatusBar";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { EPIC_CHIP, HOLD_WORDS, STATUS_LABEL, holderOf, priorityMark, statusInSentence, statusTone, type HolderView, type PriorityMarkView } from "./words";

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

/** One task as a list row says it, in columns: priority, status, id, its mark,
 * title, labels, what holds it, who has it, how long it has stood there. */
export interface TaskRowView {
  id: string;
  /** Its team: the one its holder's role is of. */
  teamId: string | null;
  /** That team's name, where the list has several; null in a team's own
   * list, and for a task under another, whose row says it. */
  team: string | null;
  /** `EPIC` on a task that has others under it (`epicChipOf`). */
  chip: string | null;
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
  /** What holds it: a sign of its own blockers, however many, then the lock of
   * the parent it waits with; none for a task nothing holds, as a closed one.
   * Its card lists the resolved too. */
  signs: HoldSign[];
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

/** The mark of a task that has others under it, whatever it was made as; null
 * for one that has none. */
export function epicChipOf(facts: Pick<TaskFacts, "epicTasks">): string | null {
  return progressOf(facts) === null ? null : EPIC_CHIP;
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

/** A task in a box of tasks: a press opens it. */
export interface TaskBoxRow {
  id: string;
  title: string;
  ring: StatusRingProps;
  /** Null where all of them are one's. */
  holder: HolderView | null;
  /** How far the tasks right under it have come; null where it is not said. */
  progress: SubtasksProgress | null;
}

/** Tasks one sign stands for, each on a line of its box. */
export interface TaskBoxView {
  /** The box's heading. */
  head: string;
  rows: TaskBoxRow[];
}

/** What holds a row's task, folded into one sign, every task of it listed in
 * its box. */
export interface HoldSign extends TaskBoxView {
  /** By what: its own blockers, or the parent it waits with. */
  by: "blockers" | "parent";
  /** What the card of the row's own task shows once a press opened it. */
  shows: CardShown;
  /** `waits on task-1 +2`: the first blocker named, the rest counted. A lock
   * has none: many rows wait with one parent. */
  text: string | null;
  /** The box whole, for a reader. */
  label: string;
}

/** The signs of what holds a task. */
function holdSignsOf({ waits, parent }: Hold, board: HeldBoard): HoldSign[] {
  const blockers = headsOf(board, waits);
  const own: HoldSign[] =
    blockers.length === 0
      ? []
      : [
          {
            by: "blockers",
            shows: { kind: "links", of: "waits" },
            text: `waits on ${blockers[0].id}${blockers.length === 1 ? "" : ` +${blockers.length - 1}`}`,
            ...boxOf(HOLD_WORDS.waitsOn, blockers, board.facts),
          },
        ];
  if (parent === null) return own;
  const waitsWith = `${HOLD_WORDS.waitsWith} ${parent.id}`;
  // A parent that waits on nothing is held by its own status: it is the row.
  const box = parent.blockers.length === 0 ? boxOf(waitsWith, headsOf(board, [parent.id]), board.facts) : boxOf(`${waitsWith}, ${HOLD_WORDS.whichWaitsOn}`, headsOf(board, parent.blockers), board.facts);
  return [...own, { by: "parent", shows: { kind: "hold" }, text: null, ...box }];
}

/** `tasks` in the box of a sign, under `head`. */
function boxOf(head: string, tasks: readonly TaskHead[], { person }: Pick<BoardFacts, "person">): Pick<HoldSign, "head" | "rows" | "label"> {
  return {
    head,
    rows: tasks.map(({ id, title, status, assignee }) => ({ id, title, ring: statusRing(status), holder: holderOf(assignee, person), progress: null })),
    label: `${head}: ${tasks.map(({ id, status }) => `${id} · ${statusInSentence(status)}`).join(", ")}`,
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
    team: over && over.head.teamId === task.teamId && isShown(over, shown) ? null : teamSaidIn(shown, task.teamId),
    chip: epicChipOf(view.facts),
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
    signs: holdSignsOf(holdOf(board, view), board),
    progress: progressOf(view.facts),
  };
}
