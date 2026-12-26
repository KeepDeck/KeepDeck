/**
 * The open task's row where it has no place of its own in the list: its group
 * or its branch is folded, or what narrows the list leaves it out. It is in
 * the list all the same, said to be the one that is open, so the walk by keys,
 * Tab and the way back have a row to stand on. One rule for every view of the
 * list, over its finished items; a view only names the task's `hosts`.
 */
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { HeldBoard } from "./boardView";
import { levelUnder, listRow, type Level, type ListItem, type ListRow } from "./listView";
import type { Narrowing } from "./queryView";
import { lastMovesOf } from "./taskAgeWords";
import { taskRowViewOf } from "./taskRowView";
import { teamSaidIn, type ShownTeam } from "./teamOnScreen";
import { OPEN_NOW } from "./words";

/** The row of the open `task` as it stands out of its place: in no group, and
 * with its team said, as nothing over it does. In a tree it stands at its
 * edge until it goes under a host. */
export function openRowOf(task: TaskView, board: HeldBoard, shown: readonly ShownTeam[], now: number, query: Narrowing, inTree: boolean): ListRow {
  const line = taskRowViewOf(task, board, now, { query, lastMoves: lastMovesOf(board), shown });
  const said = { ...line, team: teamSaidIn(shown, task.head.teamId) };
  return { ...listRow(said, { open: true, group: null, branch: inTree ? { level: 0, lead: null } : null }), mark: OPEN_NOW };
}

/** The level under the item `host`: a task's own subtasks stand one in from
 * it, the closed at the level of the line that folds them. */
function levelAt(host: ListItem | undefined): Level {
  if (host?.kind === "closed") return host.level;
  return host?.kind === "row" && host.branch ? levelUnder(host.branch.level) : 0;
}

/** The first of `hosts`, by their keys, that is in the list: where a row with
 * no place there belongs. Null when none is. */
export function hostIn(items: readonly ListItem[], hosts: readonly string[]): string | null {
  const drawn = new Set(items.map((item) => item.key));
  return hosts.find((key) => drawn.has(key)) ?? null;
}

/** The list with `row` in it: as it is when it has that row already, else with
 * it right under its host, or first with none. */
export function withOpenRow(items: ListItem[], row: ListRow | null, hosts: readonly string[]): ListItem[] {
  if (row === null || items.some((item) => item.key === row.key)) return items;
  const host = hostIn(items, hosts);
  const at = items.findIndex((item) => item.key === host) + 1;
  return [...items.slice(0, at), row.branch ? inBranch(row, levelAt(items[at - 1])) : row, ...items.slice(at)];
}

/** `row` at `level` of a tree: under a parent, whose team is said over it. */
function inBranch(row: ListRow, level: Level): ListRow {
  return { ...row, branch: { level, lead: null }, line: level === 0 ? row.line : { ...row.line, team: null } };
}
