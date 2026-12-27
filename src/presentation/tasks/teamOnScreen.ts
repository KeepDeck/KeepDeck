/** The project board, filtered by assignment. */
import type { LabelCount } from "../../ipc/generated/tasks/LabelCount";
import type { StatusCounts } from "../../ipc/generated/tasks/StatusCounts";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { ALL_TEAMS } from "../../domain/deck";
import type { HeldBoard } from "./boardView";
import { BOARD_ORDER, NO_TEAM_LABEL, teamNameIn } from "./words";

/** The project, one team or the unassigned tasks. */
export type TeamChoice = { kind: "team"; id: string } | { kind: "all" };

export const EVERY_TEAM: TeamChoice = { kind: "all" };

export const EVERY_TEAM_LABEL = "All teams";

/** A list and palette key only. Team IDs are minted with a team- prefix.
 * At the wire boundary an unassigned task always has a null team. */
export const NO_TEAM = { id: "none", name: NO_TEAM_LABEL };

export function teamKey(team: string | null): string {
  return team ?? NO_TEAM.id;
}

export function assignmentOf(key: string): string | null {
  return key === NO_TEAM.id ? null : key;
}

/** The snapshot reserves the empty key for facts about unassigned tasks. */
export function teamFacts(board: HeldBoard | null, key: string) {
  return board?.teams[assignmentOf(key) ?? ""];
}

export function oneTeam(id: string): TeamChoice {
  return { kind: "team", id };
}

/** A choice as one word: what a palette's row, the folds and a filter are
 * kept by. */
export function choiceKey(choice: TeamChoice): string;
export function choiceKey(choice: TeamChoice | null): string | null;
export function choiceKey(choice: TeamChoice | null): string | null {
  if (choice === null) return null;
  return choice.kind === "all" ? ALL_TEAMS : choice.id;
}

/** The choice `key` stands for, of a workspace with `teamIds`; null for one
 * that is not there to make any more. */
export function choiceOf(key: string, teamIds: readonly string[]): TeamChoice | null {
  if (key === ALL_TEAMS) return EVERY_TEAM;
  return key === NO_TEAM.id || teamIds.includes(key) ? oneTeam(key) : null;
}

/** Keep the project filter over any task. A missing team returns to the
 * project, a link from a narrower list follows the task's assignment. */
export function teamOnScreen(teamIds: readonly string[], chosen: TeamChoice | null, focusedTaskTeam?: string | null): TeamChoice {
  const kept = chosen && choiceOf(choiceKey(chosen), teamIds);
  if (!kept || kept.kind === "all" || focusedTaskTeam === undefined) return kept ?? EVERY_TEAM;
  return choiceOf(teamKey(focusedTaskTeam), teamIds) ?? EVERY_TEAM;
}

/** A team on screen, as the deck names it. */
export interface ShownTeam {
  id: string;
  name: string;
}

/** Of the deck's `teams`, those whose tasks are on screen. */
export function teamsShown(teams: readonly ShownTeam[], choice: TeamChoice | null, published?: HeldBoard["teams"]): readonly ShownTeam[] {
  if (choice === null) return [];
  if (choice.kind === "all") {
    // The deck and board arrive independently. Keep the card and rows
    // while the board still reports a team the deck just removed.
    const ids = new Set(teams.map((team) => team.id));
    const missing = Object.keys(published ?? {}).filter((id) => id !== "" && !ids.has(id));
    return [...teams, ...missing.map((id) => ({ id, name: id })), NO_TEAM];
  }
  return choice.id === NO_TEAM.id ? [NO_TEAM] : teams.filter((team) => team.id === choice.id);
}

/** The team's name where the list says whose a task is: only when it is of
 * several teams. */
export function teamSaidIn(shown: readonly ShownTeam[], teamId: string | null): string | null {
  return shown.length > 1 ? teamNameIn(shown, teamId) : null;
}

/** Whether the task is one of a team among `teams`. */
export function isShown(task: TaskView, teams: readonly Pick<ShownTeam, "id">[]): boolean {
  return teams.some((team) => team.id === teamKey(task.head.teamId));
}

/** How many tasks of `teams` stand in each status, as the board counts each
 * team's; undefined while none of them has a task. */
export function countsOf(board: HeldBoard | null, teams: readonly Pick<ShownTeam, "id">[]): Readonly<Record<TaskStatus, number>> | undefined {
  const [first, ...rest] = teams.flatMap(({ id }): StatusCounts[] => {
    const counts = teamFacts(board, id)?.counts;
    return counts === undefined ? [] : [counts];
  });
  if (first === undefined) return undefined;
  const sum = { ...first };
  for (const counts of rest) for (const status of BOARD_ORDER) sum[status] += counts[status];
  return sum;
}

/** The labels tasks of `teams` carry, most used first, then by name, as the
 * board lists one team's: a label two of them use is one, counted for both. */
export function labelsOf(board: HeldBoard | null, teams: readonly Pick<ShownTeam, "id">[]): readonly LabelCount[] {
  const each = teams.map(({ id }) => teamFacts(board, id)?.labels ?? []);
  if (each.length === 1) return each[0];
  const sum = new Map<string, number>();
  for (const { label, count } of each.flat()) sum.set(label, (sum.get(label) ?? 0) + count);
  return [...sum].map(([label, count]) => ({ label, count })).sort((a, b) => b.count - a.count || (a.label < b.label ? -1 : 1));
}
