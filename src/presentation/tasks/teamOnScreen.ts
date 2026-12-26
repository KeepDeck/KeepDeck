/**
 * Whose tasks the dialog shows: one team's, or those of every team the deck
 * has in the workspace. The choice of all is there from two teams on.
 */
import type { LabelCount } from "../../ipc/generated/tasks/LabelCount";
import type { StatusCounts } from "../../ipc/generated/tasks/StatusCounts";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { ALL_TEAMS } from "../../domain/deck";
import type { HeldBoard } from "./boardView";
import { BOARD_ORDER, teamNameIn } from "./words";

/** One team's board, or every team's in one list. */
export type TeamChoice = { kind: "team"; id: string } | { kind: "all" };

export const EVERY_TEAM: TeamChoice = { kind: "all" };

/** What the choice of all is called, wherever a team's name stands. */
export const EVERY_TEAM_LABEL = "All teams";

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
  if (key === ALL_TEAMS) return offersAll(teamIds) ? EVERY_TEAM : null;
  return teamIds.includes(key) ? oneTeam(key) : null;
}

/** Whether there is an "all" that is not the one team. */
export function offersAll(teams: readonly unknown[]): boolean {
  return teams.length > 1;
}

/**
 * Which board the dialog shows. A task the dialog was opened ON (a
 * notification, a deep link) names its own team, and that outranks whatever
 * team was chosen before — a link that landed on the wrong board showed
 * nothing. All teams have it in their list, so it leads nobody away from
 * them. Otherwise the person's choice, while it is there; otherwise the
 * first team.
 */
export function teamOnScreen(teamIds: readonly string[], chosen: TeamChoice | null, focusedTaskTeam: string | null): TeamChoice | null {
  const kept = chosen === null ? null : choiceOf(choiceKey(chosen), teamIds);
  if (kept?.kind === "all") return kept;
  if (focusedTaskTeam !== null && teamIds.includes(focusedTaskTeam)) return oneTeam(focusedTaskTeam);
  return kept ?? (teamIds.length === 0 ? null : oneTeam(teamIds[0]));
}

/** A team on screen, as the deck names it. */
export interface ShownTeam {
  id: string;
  name: string;
}

/** Of the deck's `teams`, those whose tasks are on screen. */
export function teamsShown(teams: readonly ShownTeam[], choice: TeamChoice | null): readonly ShownTeam[] {
  if (choice === null) return [];
  return choice.kind === "all" ? teams : teams.filter((team) => team.id === choice.id);
}

/** The team's name where the list says whose a task is: only when it is of
 * several teams. */
export function teamSaidIn(shown: readonly ShownTeam[], teamId: string): string | null {
  return shown.length > 1 ? teamNameIn(shown, teamId) : null;
}

/** Whether the task is one of a team among `teams`. */
export function isShown(task: TaskView, teams: readonly Pick<ShownTeam, "id">[]): boolean {
  return teams.some((team) => team.id === task.head.teamId);
}

/** How many tasks of `teams` stand in each status, as the board counts each
 * team's; undefined while none of them has a task. */
export function countsOf(board: HeldBoard | null, teams: readonly Pick<ShownTeam, "id">[]): Readonly<Record<TaskStatus, number>> | undefined {
  const [first, ...rest] = teams.flatMap(({ id }): StatusCounts[] => {
    const counts = board?.teams[id]?.counts;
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
  const each = teams.map(({ id }) => board?.teams[id]?.labels ?? []);
  if (each.length === 1) return each[0];
  const sum = new Map<string, number>();
  for (const { label, count } of each.flat()) sum.set(label, (sum.get(label) ?? 0) + count);
  return [...sum].map(([label, count]) => ({ label, count })).sort((a, b) => b.count - a.count || (a.label < b.label ? -1 : 1));
}
