/**
 * Who asks a board, as its doors take it: the writer as the app knows it
 * (`WriteSource`), who asks (`Asker`), and the roster of the team the
 * ask is about. This is the one builder, for the person's page and the
 * agents' commands alike. It reads the deck and decides nothing: an agent
 * is named by its seat, and what the role there may do on the board is the
 * role catalog's to say, in Rust — never the page's.
 */
import { findProjectOfPane, membersOf, teamOfPane, type Pane, type Team, type Project } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import type { Asker } from "../../ipc/generated/shell/Asker";
import { agentAsker } from "../asker";

export interface BoardCaller {
  source: WriteSource;
  asker: Asker;
  /** The roles on the team the ask is about, in deck order. */
  roster: string[];
}

/** An agent's pane placed on the deck, with how it asks its board. */
export interface AgentCaller extends BoardCaller {
  project: Project;
  pane: Pane;
  /** Its team — every agent is on one. */
  team: Team;
}

/** The roles on team `teamId` of `project`, in deck order. */
export function teamRoster(project: Pick<Project, "panes">, teamId: string | null): string[] {
  if (teamId === null) return [];
  return membersOf(project, teamId).map((pane) => pane.team.role);
}

/** The person at the page, asking the board of `project` about the tasks
 * of team `teamId`. */
export function personCaller(project: Project, teamId: string | null): BoardCaller {
  return { source: { project: project.id }, asker: { kind: "user" }, roster: teamRoster(project, teamId) };
}

/** The agent in `paneId`, asking its own team's board; null for a pane the
 * deck does not hold. */
export function agentCaller(projects: readonly Project[], paneId: string): AgentCaller | null {
  const project = findProjectOfPane(projects, paneId);
  const pane = project?.panes.find((candidate) => candidate.id === paneId);
  if (!project || !pane) return null;
  const team = teamOfPane(project, pane);
  return {
    project,
    pane,
    team,
    source: { project: project.id, team: team.id, pane: pane.id },
    asker: agentAsker(pane, team),
    roster: teamRoster(project, team.id),
  };
}
