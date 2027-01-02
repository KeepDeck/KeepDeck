/**
 * The dialog's own decisions, apart from the markup: what Escape peels,
 * what a click on a row does to the selection, what the team control
 * is, and the dialog's words.
 */
import { visibleProjects, type Project } from "../../domain/deck";
import type { TaskQuery } from "./queryView";
import { EVERY_TEAM, EVERY_TEAM_LABEL, NO_TEAM, choiceKey, choiceOf, type ShownTeam, type TeamChoice } from "./teamOnScreen";
import { NEW_TASK_LABEL } from "./words";

/**
 * What one Escape press takes away: what is open over the dialog (a
 * palette, a confirm), then the form it may stand over, then the wide view
 * back to the list, then the open task, then what narrows the list, then the
 * dialog.
 * Closing the whole dialog out from under a half-typed brief is the one
 * thing the key must never do.
 */
export function escapeTarget(state: {
  composing: boolean;
  layerOpen: boolean;
  wide: boolean;
  detailOpen: boolean;
  /** A label or a text narrows the list. */
  narrowed: boolean;
}): "layer" | "form" | "wide" | "detail" | "query" | "dialog" {
  if (state.layerOpen) return "layer";
  if (state.composing) return "form";
  if (state.wide) return "wide";
  if (state.detailOpen) return "detail";
  if (state.narrowed) return "query";
  return "dialog";
}

/** A click on a row: opens it, or puts it away when it is the open one. */
export function selectionAfterClick(open: string | null, clicked: string): string | null {
  return open === clicked ? null : clicked;
}

/** The task the dialog is on, with the project whose board holds it: a
 * task's id is a number on ITS board, and every project has a board of
 * its own. */
export interface TaskFocus {
  projectId: string;
  taskId: string;
  /** Its door asks for the task expanded, not for the list with it beside:
   * until the board has it on screen so (`named`), and of that opening alone. */
  expanded?: true;
}

/** The task open on the board of `projectId`: the focus, when it is of
 * this project. One of another project opens nothing here — the task
 * of the same number is not the one meant. */
export function focusOn(focus: TaskFocus | null, projectId: string | null): string | null {
  return focus !== null && focus.projectId === projectId ? focus.taskId : null;
}

/** The focus once the board of `projectId` opens `taskId`, or puts its
 * open task away (null). A board puts away its own task only: one open in
 * another project is there when the person comes back to it. */
export function focusAfter(focus: TaskFocus | null, projectId: string, taskId: string | null): TaskFocus | null {
  if (taskId !== null) return { projectId, taskId };
  return focusOn(focus, projectId) === null ? focus : null;
}

/** A team's board a door opens, with no task on it. It carries its
 * project, as the focus does: the dialog outlives a switch of projects,
 * and the team is of this one alone. */
export interface BoardTarget {
  projectId: string;
  teamId: string;
}

/** What the board of `projectId` starts on: the team its door named, when
 * it is of this project, else the one the stage has open, else what was
 * shown last — a team, or all of them — else the project. One no longer among
 * `teamIds` is passed over. */
export function startingTeam(
  { target, stageTeam, last }: { target: BoardTarget | null; stageTeam: string | null; last: TeamChoice | null },
  projectId: string | null,
  teamIds: readonly string[],
): TeamChoice | null {
  const named = target?.projectId === projectId ? target.teamId : null;
  for (const key of [named, stageTeam, choiceKey(last)]) {
    const choice = key === null ? null : choiceOf(key, teamIds);
    if (choice !== null) return choice;
  }
  return projectId === null ? null : EVERY_TEAM;
}

/** Where the person was on a board when they left it for an agent's pane:
 * whose tasks it showed, the team they went to, the task open and whether it
 * filled the stage, and what narrowed the list. */
export interface BoardPlace {
  shown: TeamChoice;
  /** The team of that agent: the board it is come back to from. */
  teamId: string;
  taskId: string | null;
  wide: boolean;
  query: TaskQuery;
}

/** The place the board of `projectId` opens at again: the one left, when
 * it opens by a door that names nothing — no team, no task — and starts on
 * the team they went to, or on the very list they left. */
export function placeToOpen(
  left: BoardPlace | null,
  { target, focus }: { target: BoardTarget | null; focus: TaskFocus | null },
  projectId: string | null,
  starts: TeamChoice | null,
): BoardPlace | null {
  const named = target?.projectId === projectId || focusOn(focus, projectId) !== null;
  const there = left !== null && starts !== null && [left.teamId, choiceKey(left.shown)].includes(choiceKey(starts));
  return !named && there ? left : null;
}

/** The project a door took the person from, once one took them to `target`
 * from `activeId`. The first is kept while the dialog is open (`kept`): it is
 * where the person was, whatever they were shown since. */
export function cameFromAfter(kept: string | null, activeId: string | null, target: string): string | null {
  return kept ?? (activeId === target ? null : activeId);
}

/** Where the dialog leads back to: the project the person came from, while
 * it is there to go to and is not the one on screen. */
export function backTo<T extends Pick<Project, "id" | "name" | "archived">>(cameFrom: string | null, projects: readonly T[], activeId: string | null): T | null {
  if (cameFrom === null || cameFrom === activeId) return null;
  return visibleProjects(projects).find((one) => one.id === cameFrom) ?? null;
}

/** The project and No team filters are available even without a team. */
export function teamControlView(teams: readonly ShownTeam[], choice: TeamChoice | null): { kind: "pick"; name: string } | { kind: "none" } {
  if (choice?.kind === "all") return { kind: "pick", name: EVERY_TEAM_LABEL };
  const shown = choice?.id === NO_TEAM.id ? NO_TEAM : teams.find((team) => team.id === choice?.id);
  return shown ? { kind: "pick", name: shown.name } : { kind: "none" };
}

/** The keys that go from task to task, said on the card: the arrows walk
 * too, but in the card they scroll it. */
const WALK_HINT = "J / K: next and previous task";

/** The dialog's words: its title, the team pick's name, its two buttons,
 * and the panel head's Expand/Collapse by state. */
export const DIALOG_WORDS = {
  title: "Tasks",
  place: (project: string) => `· ${project}`,
  back: (project: string) => `Back to ${project}`,
  /** The × of a line that says what was refused. */
  dismiss: "Dismiss",
  newTask: NEW_TASK_LABEL,
  close: "Close tasks",
  list: (choice: TeamChoice | null) => choice?.kind === "all" ? "All project tasks" : choice?.id === NO_TEAM.id ? "Tasks without a team" : "The team's tasks",
  /** The open task's two window buttons, as their tips say them: what the
   * press does, then the keys that need no button. */
  wideTip: (wide: boolean) => `${wide ? "Collapse" : "Expand"} — ${WALK_HINT}`,
  closeTip: `Close — ${WALK_HINT}`,
  /** The toggle's name — what it IS; its state rides aria-expanded and
   * the tip says what the next press does. */
  expand: "Expand",
} as const;
