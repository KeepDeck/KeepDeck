/**
 * The tracker's list by parent: each task under the one it is part of, three
 * levels at most on screen, so the indent never grows with depth. A task of
 * the third level that has more under it can be made the top of the list
 * (`TreeTop`), which then starts at it.
 *
 * The open tasks with subtasks come first, each with its branch, then those
 * under nothing with nothing under them, then the closed. Under a parent its
 * open subtasks, then its closed ones in one line that folds. The order is the
 * card's everywhere (`inLinkOrder`), so a step through the list and one on the
 * card lead alike.
 */
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { ALL_TEAMS } from "../../domain/deck";
import { parentsOf, taskByKey, type HeldBoard } from "./boardView";
import { inLinkOrder, subtasksOf } from "./linksView";
import { DEEPEST, levelUnder, listRow, type Level, type ListClosed, type ListItem, type RowLead } from "./listView";
import { matchesQuery, narrows, type Narrowing } from "./queryView";
import { lastMovesOf } from "./taskAgeWords";
import { taskRowViewOf, type RowContext } from "./taskRowView";
import { teamKey, teamSaidIn, type ShownTeam } from "./teamOnScreen";
import { NO_PARENT, TREE_WORDS } from "./words";

/** What of the tree is folded. */
export interface TreeFolds {
  /** The parents shut, by uid; and while the list is narrowed the "closed"
   * lines too, by their keys. */
  folded: ReadonlySet<string>;
  /** The "closed" lines opened, by their keys: each is shut at first. Null
   * while the list is narrowed: each is open then until it is shut. */
  opened: ReadonlySet<string> | null;
}

/** The task the list `list` (`choiceKey`) starts at, by its uid. */
export interface TreeTop {
  list: string;
  uid: string;
}

/** The key of the line that folds the closed tasks under the task `uid`, or
 * with null those under nothing. */
const closedKey = (uid: string | null) => `closed:${uid ?? ""}`;

const LOOSE_KEY = "loose";

/** The items of the tree: of all the `tasks`, those of the teams `shown`, or
 * of `top` and what is under it. Narrowed, what matches is drawn with every
 * parent over it; what stands deeper than the third level, right under its
 * parent there. */
export function treeViewOf(
  tasks: readonly TaskView[],
  board: HeldBoard,
  shown: readonly ShownTeam[],
  now: number,
  query: Narrowing,
  folds: TreeFolds,
  top: TaskView | null,
  openId: string | null,
): ListItem[] {
  const context: RowContext = { query, lastMoves: lastMovesOf(board), shown };
  const narrowed = narrows(query);
  // A filtered-out parent must not hide a matching child, and a visible
  // parent must not bring a different team's children into this list.
  const visible = new Set(tasks.map((task) => task.head.uid));
  const included = (task: TaskView) => visible.has(task.head.uid);
  const children = (id: string) => {
    const { open, closed } = subtasksOf(board, id);
    return { open: open.filter(included), closed: closed.filter(included) };
  };
  const matches = narrowed ? matchesOf(tasks, board, query, included) : null;
  const drawn = (of: readonly TaskView[]) => (matches === null ? of : of.filter((task) => matches.kept.has(task.head.uid)));
  // The top's team is said by nothing over it: its parent is not drawn.
  const lineOf = (task: TaskView) => {
    const line = taskRowViewOf(task, board, now, context);
    return task === top ? { ...line, team: teamSaidIn(shown, task.head.teamId) } : line;
  };
  const rowOf = (task: TaskView, level: Level, lead: RowLead | null) =>
    listRow(lineOf(task), { open: task.head.id === openId, group: null, branch: { level, lead } });

  const branchOf = (task: TaskView, level: Level): ListItem[] => {
    const { id, uid } = task.head;
    if (level === DEEPEST) {
      const { open, closed } = children(id);
      const leads = !narrowed && open.length + closed.length > 0;
      return [rowOf(task, level, leads ? { kind: "down", uid } : null), ...(matches?.deep.get(uid) ?? []).map((deep) => rowOf(deep, DEEPEST, null))];
    }
    const under = children(id);
    const open = drawn(under.open);
    if (open.length + drawn(under.closed).length === 0) return [rowOf(task, level, null)];
    // The top is what the list is of: it does not fold.
    const isTop = task === top;
    const isOpen = isTop || !folds.folded.has(uid);
    const row = rowOf(task, level, isTop ? null : { kind: "fold", uid, open: isOpen });
    const next = levelUnder(level);
    return isOpen ? [row, ...open.flatMap((one) => branchOf(one, next)), ...closedOf(uid, under.closed, next)] : [row];
  };

  const closedOf = (uid: string | null, all: readonly TaskView[], level: Level): ListItem[] => {
    const closed = drawn(all);
    if (closed.length === 0) return [];
    const key = closedKey(uid);
    const folded = folds.opened === null ? folds.folded.has(key) : !folds.opened.has(key);
    const line: ListClosed = { kind: "closed", key, status: null, edge: null, level, label: TREE_WORDS.closed(countOf(closed, all, narrowed)), folded };
    return folded ? [line] : [line, ...closed.flatMap((one) => branchOf(one, level))];
  };

  if (top !== null) return branchOf(top, 0);
  const roots = inLinkOrder(board, tasks.filter((task) => {
    const parent = task.facts.epic === null ? undefined : taskByKey(board, task.facts.epic);
    return !parent || !included(parent);
  }));
  const isParent = ({ head }: TaskView) => {
    const { open, closed } = children(head.id);
    return open.length + closed.length > 0;
  };
  const allLoose = roots.open.filter((task) => !isParent(task));
  const loose = drawn(allLoose);
  return [
    ...drawn(roots.open.filter(isParent)).flatMap((task) => branchOf(task, 0)),
    ...(loose.length === 0 ? [] : [looseHeading(countOf(loose, allLoose, narrowed)), ...loose.map((task) => rowOf(task, 0, null))]),
    ...closedOf(null, roots.closed, 0),
  ];
}

/** What the narrowed tree draws: what matches and all that is over it, by
 * uid; and what matches deeper than the third level, by the uid of its parent
 * there. */
function matchesOf(tasks: readonly TaskView[], board: HeldBoard, query: Narrowing, included: (task: TaskView) => boolean): { kept: ReadonlySet<string>; deep: ReadonlyMap<string, readonly TaskView[]> } {
  const kept = new Set<string>();
  const deep = new Map<string, TaskView[]>();
  const { open, closed } = inLinkOrder(board, tasks.filter((task) => matchesQuery(task, query)));
  for (const task of [...open, ...closed]) {
    const all = parentsOf(board, task);
    let start = all.length;
    while (start > 0 && included(all[start - 1])) start--;
    const parents = all.slice(start);
    for (const one of [...parents, task]) kept.add(one.head.uid);
    if (parents.length <= DEEPEST) continue;
    const { uid } = parents[DEEPEST].head;
    deep.set(uid, [...(deep.get(uid) ?? []), task]);
  }
  return { kept, deep };
}

/** `21`, or `3 / 21` narrowed: those drawn, of all. */
const countOf = (drawn: readonly TaskView[], all: readonly TaskView[], narrowed: boolean) => (narrowed ? `${drawn.length} / ${all.length}` : `${all.length}`);

function looseHeading(count: string): ListItem {
  return { kind: "work", key: LOOSE_KEY, status: null, title: NO_PARENT, count: { text: count, label: TREE_WORDS.loose(count) }, team: null, opens: null, edge: null };
}

/** What the row of `task` goes under in the tree when its own place is not
 * drawn: from the nearest, each parent, and before it the line that folds its
 * closed tasks, when this one, or what it is under, is one of them. */
export function treeHostsOf(task: TaskView, board: HeldBoard): string[] {
  const line = [...parentsOf(board, task), task];
  return line
    .map((one, at) => {
      const over = at === 0 ? null : line[at - 1].head;
      const closed = board.facts.open.includes(one.head.status) ? [] : [closedKey(over?.uid ?? null)];
      return over === null ? closed : [...closed, over.id];
    })
    .reverse()
    .flat();
}

/** The task the list `key` (`choiceKey`) starts at; null for one that shows
 * all: none was chosen there, or it is gone from the board or the team. */
export function topOn({ treeTop }: { treeTop: TreeTop | null }, key: string | null, board: HeldBoard): TaskView | null {
  if (treeTop === null || treeTop.list !== key) return null;
  const task = board.tasks[treeTop.uid];
  return task !== undefined && (key === ALL_TEAMS || teamKey(task.head.teamId) === key) ? task : null;
}

/** The line over a tree that starts at `top`: up to its parent, null with none
 * over it, and to all the tasks. */
export interface TopView {
  up: { uid: string; title: string; label: string } | null;
}

export function topViewOf(top: TaskView, board: HeldBoard): TopView {
  const over = top.facts.epic === null ? undefined : taskByKey(board, top.facts.epic);
  return { up: over ? { uid: over.head.uid, title: over.head.title, label: TREE_WORDS.up(over.head.title) } : null };
}
