/**
 * What the main window's palette (⌘K) offers: the teams of every workspace,
 * the ones last on screen first, once something is typed the agents too, and
 * inside a team its agents. A section has a builder of its own, and a row
 * says what its pick does.
 */
import { membersOf, teamsOf, visibleWorkspaces, type Pane, type Team, type Workspace } from "../../domain/deck";
import { foldFrame, type PaneActivity } from "../../domain/status";
import { byCount } from "../countWords";
import { matching, readAgain, rowCount, type RowSection, type SearchedRow } from "../rowSearch";
import { teamDot, type TeamCardDot } from "../teamCardView";
import type { GoToState, GoToStep } from "./goToStep";

/** Where a pick leads. */
export type GoToPlace = { kind: "team"; wsId: string; teamId: string } | { kind: "agent"; wsId: string; paneId: string };

/** What the pick of a row does: it leads somewhere, or looks inside without
 * going there. */
export type GoToPick = GoToPlace | { kind: "look"; step: GoToStep };

export interface GoToRow extends SearchedRow {
  /** What the row is known by. */
  value: string;
  /** What it is doing, at its end. */
  aside: string;
  /** The dot before it, the team's own. */
  dot: string;
  pick: GoToPick;
  /** What Tab does on it, and in what word. */
  tab?: { does: string; pick: GoToPick };
}

export interface GoToView {
  label: string;
  placeholder: string;
  /** Which list it is: the first, or that of what is looked into. */
  list: string;
  /** What is looked into, by name; null at the first list. */
  crumb: string | null;
  sections: readonly RowSection<GoToRow>[];
  /** What it says with no row left. */
  empty: string;
  /** The row the highlight comes back to. */
  startsOn: string | null;
}

export const GO_TO_WORDS = {
  label: "Go to",
  /** The bar's button: its tip, and the keys it shows. */
  tip: "Go to a team or an agent",
  keys: "⌘K",
  placeholder: "Go to a team or an agent…",
  recent: "Recent teams",
  teams: "Teams",
  agents: "Agents",
  /** What Tab on a team shows. */
  look: "agents",
  inside: (team: string) => `Agents of ${team}`,
  findAgent: "Find an agent…",
  nothing: (text: string) => `No team or agent matches “${text}”`,
  noTeam: "There is no other team",
  noAgent: "No agents on this team",
} as const;

/** What the palette reads of the app. */
export interface GoToFacts {
  workspaces: readonly Workspace[];
  /** The workspace on screen, and the team open there or null. */
  activeId: string;
  openTeamId: string | null;
  /** The teams last on screen, the latest first. */
  recentTeams: readonly string[];
  activities: ReadonlyMap<string, PaneActivity>;
}

/** A team where it stands. */
interface TeamAt {
  ws: Workspace;
  team: Team;
  members: readonly Pane[];
}

export function goToView(facts: GoToFacts, { text, step, left }: GoToState): GoToView {
  const teams = teamsByRecency(facts);
  // One that is gone meanwhile is looked into no more.
  const inside = step === null ? undefined : teams.find(({ team }) => team.id === step.id);
  const isTyped = text.trim() !== "";
  const offered = inside
    ? [agentsInside(inside, facts)]
    : isTyped
      ? [teamsSection(GO_TO_WORDS.teams, teams, facts), agentsSection(teams, facts)]
      : [teamsSection(GO_TO_WORDS.recent, teams, facts)];
  const found = matching(offered, text);
  return {
    label: inside ? GO_TO_WORDS.inside(inside.team.name) : GO_TO_WORDS.label,
    placeholder: inside ? GO_TO_WORDS.findAgent : GO_TO_WORDS.placeholder,
    list: inside ? `team:${inside.team.id}` : "",
    crumb: inside?.team.name ?? null,
    // Names the app knows: what finds none is read by the other layout too.
    sections: rowCount(found) > 0 ? found : (readAgain(offered, text)?.sections ?? found),
    empty: isTyped ? GO_TO_WORDS.nothing(text.trim()) : inside ? GO_TO_WORDS.noAgent : GO_TO_WORDS.noTeam,
    startsOn: inside ? null : (left?.row ?? null),
  };
}

/** Every team a person may go to: those last on screen, the latest first,
 * then the rest as the deck has them. */
function teamsByRecency({ workspaces, recentTeams }: GoToFacts): TeamAt[] {
  const rank = new Map(recentTeams.map((id, at) => [id, at]));
  const rankOf = ({ team }: TeamAt) => rank.get(team.id) ?? recentTeams.length;
  return visibleWorkspaces(workspaces)
    .flatMap((ws) => teamsOf(ws).map((team) => ({ ws, team, members: membersOf(ws, team.id) })))
    .sort((a, b) => rankOf(a) - rankOf(b));
}

/** The teams to go to: all but the one open now. */
function teamsSection(title: string, teams: readonly TeamAt[], { activeId, openTeamId, activities }: GoToFacts): RowSection<GoToRow> {
  return {
    title,
    items: teams
      .filter(({ team }) => team.id !== openTeamId)
      .map(({ ws, team, members }) => {
        const dot = teamDot(team, members.map((pane) => activities.get(pane.id)));
        const state = teamWords(dot, members, activities);
        return {
          value: team.id,
          name: team.name,
          also: ws.name,
          aside: ws.id === activeId ? state : `${ws.name} · ${state}`,
          dot: `team-dot team-dot--${dot}`,
          pick: { kind: "team", wsId: ws.id, teamId: team.id },
          tab: members.length === 0 ? undefined : { does: GO_TO_WORDS.look, pick: { kind: "look", step: { kind: "team", id: team.id } } },
        };
      }),
  };
}

/** The agents of all teams, found by their team and workspace too. */
function agentsSection(teams: readonly TeamAt[], facts: GoToFacts): RowSection<GoToRow> {
  return {
    title: GO_TO_WORDS.agents,
    items: teams.flatMap(({ ws, team, members }) =>
      members.map((pane) => {
        const row = agentRow(ws, pane, facts);
        return { ...row, also: `${team.name} ${ws.name}`, aside: `${team.name} · ${row.aside}` };
      }),
    ),
  };
}

/** The agents of the one team looked into, which the crumb names. */
function agentsInside({ ws, members }: TeamAt, facts: GoToFacts): RowSection<GoToRow> {
  return { title: GO_TO_WORDS.agents, items: members.map((pane) => agentRow(ws, pane, facts)) };
}

function agentRow(ws: Workspace, pane: Pane, { activities }: GoToFacts): GoToRow {
  const frame = foldFrame([activities.get(pane.id)?.state]);
  return {
    value: pane.id,
    name: pane.team.role,
    aside: pane.idle ? STOPPED : AGENT_WORDS[frame],
    dot: `team-dot team-dot--${frame}`,
    pick: { kind: "agent", wsId: ws.id, paneId: pane.id },
  };
}

/** With no process behind it. One that runs and reports nothing is idle. */
const STOPPED = "stopped";

const AGENT_WORDS: Record<ReturnType<typeof foldFrame>, string> = {
  failed: "failed",
  waiting: "needs you",
  working: "working",
  done: "done",
  none: "idle",
};

/** What a team is doing, by its dot: the two never disagree. */
function teamWords(dot: TeamCardDot, members: readonly Pane[], activities: ReadonlyMap<string, PaneActivity>): string {
  const count = (state: PaneActivity["state"]) => members.filter((pane) => activities.get(pane.id)?.state === state).length;
  switch (dot) {
    case "failed": {
      const failed = count("failed");
      return failed > 0 ? `${failed} failed` : "no directory";
    }
    case "waiting": {
      const waiting = count("waiting");
      return `${waiting} ${byCount(waiting, "needs", "need")} you`;
    }
    case "creating":
      return "creating the worktree";
    case "working":
      return `${count("working")} of ${members.length} working`;
    case "done":
      return "done";
    case "none":
      if (members.length === 0) return "empty";
      return members.every((pane) => pane.idle !== undefined) ? STOPPED : "idle";
  }
}
