/**
 * What the bell says — its badge, and the "Needs you" list in its panel — decided apart from the markup, the [`stripView`] precedent.
 *
 * The list is the deck's answer to "who is blocked on me", across every
 * project: an agent waiting for a person, or one whose turn died. Failed
 * rows lead (a dead turn does nothing until someone looks), then waiting;
 * inside each, the longest-blocked first. Working and done agents are not
 * here — the tiles and the tray already say them, and a list of everything
 * is a list of nothing.
 */
import { blockedAgents, paneDisplayTitle, type TitleAgent, type Project } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import { activityBadge } from "./activityBadge";
import { badgeCount } from "./countWords";
import type { HeldBoard } from "./tasks/boardView";
import { paneTaskOf } from "./tasks/paneTaskView";
import { formatAge } from "./format";

/** A row's state — one that needs a person (`needsPerson`). */
export type NeedsYouTone = PaneActivity["state"];

/** What the rows read of an agent's kind. */
export type NeedsYouAgent = TitleAgent & { failureLabels?: Readonly<Record<string, string>> };

/** One agent that is blocked on the person. */
export interface NeedsYouRow {
  projectId: string;
  paneId: string;
  tone: NeedsYouTone;
  /** The agent's name, as its tile says it. */
  title: string;
  /** The task it is on, as its pane's header names it, and where it is: the
   * project, its team and its role. No task while its project's board is
   * not held. */
  about: string;
  /** Each task it has under way on a line of its own; null with none. */
  tip: readonly string[] | null;
  /** Why it needs you, in the header's words ("Needs approval"). */
  label: string;
  /** When it became blocked — [`needsYouAge`] words it against the instant
   * the panel opened, so the rows need no clock and the app no tick. */
  since: number;
}

/** What the bell shows: its unread badge and its name. The bell is the
 * in-app notification list's — with the list off there is no bell — and
 * the agents that need the person sit at the top of its panel, not on it. */
export interface BellTrigger {
  badge: string | null;
  label: string;
}

/** The blocked agents (domain `blockedAgents`: who, and in what order), in
 * words. `boardOf` answers a project's board, where one is held. */
export function needsYouRows(
  projects: readonly Project[],
  activities: ReadonlyMap<string, PaneActivity>,
  agents: readonly NeedsYouAgent[],
  boardOf: (projectId: string) => HeldBoard | null,
): NeedsYouRow[] {
  return blockedAgents(projects, activities).map(({ project, pane, index, team, activity, since }) => {
    const task = paneTaskOf(boardOf(project.id), pane.team);
    const onTask = task === null ? [] : [task.more === null ? task.id : `${task.id} ${task.more.text}`];
    return {
      projectId: project.id,
      paneId: pane.id,
      tone: activity.state,
      title: paneDisplayTitle(pane, index, agents),
      about: [...onTask, project.name, team.name, pane.team.role].join(" · "),
      tip: task && task.tip,
      label: activityBadge(activity, agents.find((agent) => agent.id === pane.agentType)?.failureLabels).label,
      since,
    };
  });
}

/** How long `row`'s agent has been blocked, as of `now` ("4m"). */
export function needsYouAge(row: NeedsYouRow, now: number): string {
  return formatAge(row.since, now, "bare");
}

/** The bell for `unread` unread notifications. */
export function bellTrigger(unread: number): BellTrigger {
  return {
    badge: unread > 0 ? badgeCount(unread) : null,
    label: unread > 0 ? `${ATTENTION_WORDS.notifications} (${unread} unread)` : ATTENTION_WORDS.notifications,
  };
}

/** Every word the attention panel says. */
export const ATTENTION_WORDS = {
  needsYou: "Needs you",
  notifications: "Notifications",
  markAllRead: "Mark all read",
  clearAll: "Clear all",
  /** What the notification feed says while it holds nothing. */
  feedEmpty: "Nothing yet",
} as const;
