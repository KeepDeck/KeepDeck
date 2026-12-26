/**
 * A board as the page holds it, folded from what its machine publishes
 * (`src/app/tasks/boardFeed.ts` keeps it): the shape every view of a board
 * reads. Here, in presentation, so a view model takes it without reaching
 * into the app's wiring.
 */
import type { BoardFacts } from "../../ipc/generated/tasks/BoardFacts";
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { LoadFault } from "../../ipc/generated/tasks/LoadFault";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import type { Saving } from "../../ipc/generated/tasks/Saving";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { TeamFacts } from "../../ipc/generated/tasks/TeamFacts";

/** A board held, as the page holds it. */
export interface HeldBoard {
  /** The board's revision: the one an intent's answer names. */
  rev: number;
  /** Every task, by uid. A Delta carries no order, and every list sorts by
   * its own: the queue, or the history. */
  tasks: Readonly<Record<string, TaskView>>;
  /** Their keys in the order work is handed out in, all teams together. */
  queue: readonly string[];
  /** Each team with tasks on the board. */
  teams: Readonly<Record<string, TeamFacts>>;
  facts: BoardFacts;
  saving: Saving;
}

/** Where a board's life stands, as the page holds it. */
export type ViewStage =
  | { kind: "loading" }
  | { kind: "unreadable"; fault: LoadFault }
  | { kind: "ready"; board: HeldBoard }
  | { kind: "forgetting" };

/** One workspace's board, as its life was last published. */
export interface BoardView {
  ws: string;
  life: number;
  /** The machine's state version the view stands at. */
  version: number;
  stage: ViewStage;
}

/** What the feed took from the channel besides the views: a view started
 * over, a Delta landed, changes withdrawn, a life gone. The open task and
 * the announcements follow these. */
export type Landed =
  | { kind: "board"; ws: string; view: BoardView }
  | { kind: "delta"; ws: string; delta: Delta }
  | { kind: "withdrawn"; ws: string; life: number; notices: Notice[] }
  | { kind: "gone"; ws: string; life: number };

/** The board a view holds, in a stage that holds one. */
export function heldBoard(view: BoardView | null): HeldBoard | null {
  return view?.stage.kind === "ready" ? view.stage.board : null;
}

/** The tasks of team `teamId` on `board`, in no order of their own: each
 * view orders them as it shows them. */
export function viewsOfTeam(board: HeldBoard, teamId: string): TaskView[] {
  return Object.values(board.tasks).filter((task) => task.head.teamId === teamId);
}

/**
 * The tasks `role` of team `teamId` holds in one of `statuses`, in the order
 * they matter to it: those under way first, by the ladder — being done, then
 * held up, then in review — then the rest, and within a status by the queue.
 * One with work under way below it comes after all others: the subtask in
 * hand is named before its parent.
 */
export function heldByRole(board: HeldBoard, { teamId, role }: { teamId: string; role: string }, statuses: readonly TaskStatus[]): TaskView[] {
  const { underWay } = board.facts;
  const inQueue = byQueue(board);
  const over = ({ facts }: TaskView) => Number(facts.underWayBelow);
  const step = ({ head }: TaskView) => (underWay.includes(head.status) ? underWay.indexOf(head.status) : underWay.length);
  return viewsOfTeam(board, teamId)
    .filter(({ head }) => head.assignee === role && statuses.includes(head.status))
    .sort((a, b) => over(a) - over(b) || step(a) - step(b) || inQueue(a.head.id, b.head.id));
}

/** Each held board's tasks by key, made once per board: a held board is
 * never changed, only replaced. */
const byKey = new WeakMap<HeldBoard, ReadonlyMap<string, TaskView>>();

/** The task `key` names on `board`: the facts name tasks by key, the board
 * holds them by uid. */
export function taskByKey(board: HeldBoard, key: string): TaskView | undefined {
  let keys = byKey.get(board);
  if (keys === undefined) {
    keys = new Map(Object.values(board.tasks).map((task) => [task.head.id, task]));
    byKey.set(board, keys);
  }
  return keys.get(key);
}

/** The parents of `task` on `board`, topmost first, however deep it stands. A
 * parent the board does not hold ends the way up, and so does one met
 * already. */
export function parentsOf(board: HeldBoard, task: TaskView): TaskView[] {
  const seen = new Set([task.head.id]);
  const parents: TaskView[] = [];
  for (let key = task.facts.epic; key !== null && !seen.has(key); ) {
    seen.add(key);
    const parent = taskByKey(board, key);
    if (parent === undefined) break;
    parents.unshift(parent);
    key = parent.facts.epic;
  }
  return parents;
}

/** The order work is handed out in: by the board's queue, one the queue does
 * not name after those it does. */
export function byQueue({ queue }: HeldBoard): (a: string, b: string) => number {
  const place = new Map(queue.map((key, at) => [key, at]));
  return (a, b) => (place.get(a) ?? queue.length) - (place.get(b) ?? queue.length);
}

/** The views of the tasks `keys` name, each found on `board`; a key it does
 * not hold names none. */
export function viewsOf(board: HeldBoard, keys: readonly string[]): TaskView[] {
  return keys.flatMap((key) => taskByKey(board, key) ?? []);
}

/** The heads of the tasks `keys` name, each found on `board`; a key it
 * does not hold names none. */
export function headsOf(board: HeldBoard, keys: readonly string[]): TaskHead[] {
  return viewsOf(board, keys).map((task) => task.head);
}
