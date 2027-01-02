/**
 * What the main window's palette (⌘K) offers: the teams of every project,
 * the ones last on screen first, once something is typed the agents too, and
 * inside a team its agents. A section has a builder of its own, and a row
 * says what its pick does.
 */
import { findTeam, paneIsSuspended, membersOf, teamsOf, visibleProjects, type Pane, type RunningTeams, type TeamActs, type Team, type Project } from "../../domain/deck";
import type { AgentMark, MarkOf } from "../agentMark";
import { byCount } from "../countWords";
import { matchesEitherLayout, matching, readAgain, rowCount, type RowSection, type SearchedRow } from "../rowSearch";
import { teamDot, type TeamCardDot } from "../teamCardView";

/** Where a pick leads. */
export type GoToPlace = { kind: "team"; projectId: string; teamId: string } | { kind: "agent"; projectId: string; paneId: string };

export interface GoToRow extends SearchedRow {
  /** What the row is known by. */
  value: string;
  /** What it is doing, at its end. */
  aside: string;
  /** The dot before it, the team's own. */
  dot: string;
  teamId: string;
  pick: GoToPlace;
  members?: string;
}

export interface GoToView {
  placeholder: string;
  /** What is looked into, by name; null at the first list. */
  crumb: string | null;
  sections: readonly RowSection<GoToRow>[];
  /** What it says with no row left. */
  empty: string;
}

export const GO_TO_WORDS = {
  label: "Go to",
  /** The bar's button: its tip, and the keys it shows. */
  tip: "Go to a team, agent or task",
  keys: "⌘K",
  placeholder: "Go to a team, agent or task…",
  recent: "Recent teams",
  teams: "Teams",
  agents: "Agents",
  /** The secondary action on a team. */
  look: "agents",
  findAgent: "Find an agent…",
  nothing: (text: string) => `Nothing matches “${text}”`,
  noTeam: "There is no other team",
  noRunning: "No running teams to show",
  noAgent: "No agents on this team",
} as const;

/** What the palette reads of the app. */
export interface GoToFacts {
  projects: readonly Project[];
  /** The project on screen, and the team open there or null. */
  activeId: string;
  openTeamId: string | null;
  /** The teams last on screen, the latest first. */
  recentTeams: readonly string[];
  markOf: MarkOf;
  /** The running teams from lifecycle, or null to show all teams. */
  teamFilter: RunningTeams | null;
  teamActs?(projectId: string, teamId: string): TeamActs | null;
}

export function teamVisible({ teamFilter }: GoToFacts, id: string): boolean {
  return !teamFilter || Array.isArray(teamFilter[id]);
}

/** A team where it stands. */
interface TeamAt {
  project: Project;
  team: Team;
  members: readonly Pane[];
}

export function goToView(facts: GoToFacts, text: string, insideTeam?: string): GoToView {
  const teams = teamsByRecency(facts);
  // One that is gone meanwhile is looked into no more.
  const inside = teams.find(({ team }) => team.id === insideTeam);
  const isTyped = text.trim() !== "";
  const offered = inside
    ? [agentsInside(inside, facts)]
    : isTyped
      ? [teamsSection(GO_TO_WORDS.teams, teams, facts), agentsSection(teams, facts)]
      : [teamsSection(GO_TO_WORDS.recent, teams, facts)];
  const found = matching(offered, text);
  return {
    placeholder: inside ? GO_TO_WORDS.findAgent : GO_TO_WORDS.placeholder,
    crumb: inside?.team.name ?? null,
    // Names the app knows: what finds none is read by the other layout too.
    sections: rowCount(found) > 0 ? found : (readAgain(offered, text)?.sections ?? found),
    empty: isTyped ? GO_TO_WORDS.nothing(text.trim()) : inside ? GO_TO_WORDS.noAgent : facts.teamFilter ? GO_TO_WORDS.noRunning : GO_TO_WORDS.noTeam,
  };
}

/** Every team a person may go to: those last on screen, the latest first,
 * then the rest as the deck has them. */
function teamsByRecency(facts: GoToFacts): TeamAt[] {
  const { projects, recentTeams } = facts;
  const rank = new Map(recentTeams.map((id, at) => [id, at]));
  const rankOf = ({ team }: TeamAt) => rank.get(team.id) ?? recentTeams.length;
  return visibleProjects(projects)
    .flatMap((project) => teamsOf(project)
      .filter((team) => teamVisible(facts, team.id))
      .map((team) => ({ project, team, members: membersOf(project, team.id) })))
    .sort((a, b) => rankOf(a) - rankOf(b));
}

const teamTerms = (project: Project, team: Team) => ({ name: team.name, also: project.name });
const agentTerms = (project: Project, team: Team, pane: Pane) => ({ name: pane.team.role, also: `${team.name} ${project.name}` });

/** After a miss in the running list, any match in the full deck is hidden.
 * A stopped member can belong to a visible team. No marks or ordering needed. */
export function anyDestinationMatches({ projects, openTeamId }: GoToFacts, text: string): boolean {
  const matches = matchesEitherLayout(text);
  return visibleProjects(projects).some((project) =>
    teamsOf(project).some((team) => team.id !== openTeamId && matches(teamTerms(project, team))) ||
    project.panes.some((pane) => {
      const team = findTeam(project, pane.team.teamId);
      return team !== undefined && matches(agentTerms(project, team, pane));
    }),
  );
}

function fullySuspended(members: readonly Pane[]): boolean {
  return members.length > 0 && members.every(paneIsSuspended);
}

/** The teams to go to: all but the one open now. */
function teamsSection(title: string, teams: readonly TeamAt[], facts: GoToFacts): RowSection<GoToRow> {
  const { activeId, openTeamId, markOf } = facts;
  return {
    title,
    items: teams
      .filter(({ team }) => team.id !== openTeamId)
      .map(({ project, team, members }) => {
        const marks = members.map((pane) => markOf(pane.id));
        const dot = teamDot(team, marks);
        const state = fullySuspended(members) ? "suspended" : teamWords(dot, marks);
        return {
          value: team.id,
          teamId: team.id,
          ...teamTerms(project, team),
          aside: project.id === activeId ? state : `${project.name} · ${state}`,
          dot: `team-dot team-dot--${dot}`,
          pick: { kind: "team", projectId: project.id, teamId: team.id },
          members: members.length ? GO_TO_WORDS.look : undefined,
        };
      }),
  };
}

/** Keep the full roster for the team count, and filter individual rows. */
function visibleAgents({ members, team }: TeamAt, { teamFilter }: GoToFacts): readonly Pane[] {
  if (!teamFilter) return members;
  const running = new Set(teamFilter[team.id]);
  return members.filter((pane) => running.has(pane.id));
}

/** The agents of all teams, found by their team and project too. */
function agentsSection(teams: readonly TeamAt[], facts: GoToFacts): RowSection<GoToRow> {
  return {
    title: GO_TO_WORDS.agents,
    items: teams.flatMap((entry) => visibleAgents(entry, facts).map((pane) => agentRow(entry.project, pane, facts, entry.team))),
  };
}

/** The agents of the one team looked into, which the crumb names. */
function agentsInside(entry: TeamAt, facts: GoToFacts): RowSection<GoToRow> {
  return { title: GO_TO_WORDS.agents, items: visibleAgents(entry, facts).map((pane) => agentRow(entry.project, pane, facts)) };
}

function agentRow(project: Project, pane: Pane, { markOf }: GoToFacts, team?: Team): GoToRow {
  const mark = markOf(pane.id);
  const aside = paneIsSuspended(pane) ? "suspended" : AGENT_WORDS[mark];
  return {
    value: pane.id,
    teamId: pane.team.teamId,
    ...(team ? agentTerms(project, team, pane) : { name: pane.team.role }),
    aside: team ? `${team.name} · ${aside}` : aside,
    dot: `team-dot team-dot--${mark}`,
    pick: { kind: "agent", projectId: project.id, paneId: pane.id },
  };
}

const AGENT_WORDS: Record<AgentMark, string> = {
  failed: "failed",
  waiting: "needs you",
  working: "working",
  done: "done",
  idle: "idle",
  starting: "starting",
  stopped: "stopped",
};

/** What a team is doing, by its dot: the two never disagree. */
function teamWords(dot: TeamCardDot, marks: readonly AgentMark[]): string {
  const count = (mark: AgentMark) => marks.filter((one) => one === mark).length;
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
      return `${count("working")} of ${marks.length} working`;
    case "stopped":
      return marks.length === 0 ? "empty" : AGENT_WORDS.stopped;
    case "done":
    case "idle":
    case "starting":
      return AGENT_WORDS[dot];
  }
}
