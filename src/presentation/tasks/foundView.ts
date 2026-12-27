/**
 * What a search of the workspace's tasks says on the page: where a task was
 * found, a task found by its number on another team's board, and what the
 * answer leaves out. The matching itself is the board's (`tasks_search`).
 */
import type { Match } from "../../ipc/generated/tasks/Match";
import type { Matched } from "../../ipc/generated/tasks/Matched";
import type { Matches } from "../../ipc/generated/tasks/Matches";
import { taskByKey, type HeldBoard } from "./boardView";
import { isShown, type ShownTeam } from "./teamOnScreen";
import { teamNameIn } from "./words";

/** The search's last answer, and the text it is for: null matches when it
 * was not answered. */
export interface TextAnswer {
  text: string;
  matches: Matches | null;
}

export const FOUND_WORDS = {
  brief: "in the brief",
  comment: (n: number) => `in comment ${n}`,
  elsewhere: (id: string, team: string | null) => team === null ? `${id} has no team` : `${id} is on team ${team}`,
  more: "Only the best matches are shown. Type more to narrow.",
  failed: "The search was not answered, so the text narrows nothing.",
} as const;

/** Where in a task the found words stand. */
export function placeWords(from: Matched): string {
  return from.kind === "brief" ? FOUND_WORDS.brief : FOUND_WORDS.comment(from.n);
}

/** What was found, by the task's key. */
export function foundByKey(matches: Matches): ReadonlyMap<string, Match> {
  return new Map(matches.hits.map((hit) => [hit.id, hit]));
}

/** The task whose number the text is, when it is of none of the teams
 * `shown`: its key, and its team by name. */
export function elsewhere(matches: Matches, board: HeldBoard, shown: readonly Pick<ShownTeam, "id">[], teams: readonly ShownTeam[]): { id: string; team: string | null } | null {
  const numbered = matches.hits.find((hit) => hit.number);
  const task = numbered && taskByKey(board, numbered.id);
  return task === undefined || isShown(task, shown) ? null : { id: task.head.id, team: task.head.teamId === null ? null : teamNameIn(teams, task.head.teamId) };
}

/** What the head of the list says of the search, a line each. */
export function searchNotes(answer: TextAnswer | null, board: HeldBoard, shown: readonly Pick<ShownTeam, "id">[], teams: readonly ShownTeam[]): readonly string[] {
  if (answer === null) return [];
  if (answer.matches === null) return [FOUND_WORDS.failed];
  const other = elsewhere(answer.matches, board, shown, teams);
  return [...(other ? [FOUND_WORDS.elsewhere(other.id, other.team)] : []), ...(answer.matches.more ? [FOUND_WORDS.more] : [])];
}
