/**
 * Who asks a board, as its doors take it: the writer as the app knows it
 * (`WriteSource`), the actor the rules judge (`Actor`), and the roster of
 * the team the ask is about. This is the one builder, for the person's page
 * and the agents' commands alike. It reads the deck and decides nothing:
 * whether the caller may do what it asks is the board's to say.
 */
import { findWorkspaceOfPane, membersOf, teamOfPane, type Pane, type Team, type Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import { roleOfSeat, seatOf } from "../../domain/mail";
import type { Actor } from "../../ipc/generated/tasks/Actor";

export interface BoardCaller {
  source: WriteSource;
  actor: Actor;
  /** The roles on the team the ask is about, in deck order. */
  roster: string[];
}

/** An agent's pane placed on the deck, with how it asks its board. */
export interface AgentCaller extends BoardCaller {
  workspace: Workspace;
  pane: Pane;
  /** Its team — every agent is on one. */
  team: Team;
}

/** The roles on team `teamId` of `workspace`, in deck order. */
export function teamRoster(workspace: Pick<Workspace, "panes">, teamId: string): string[] {
  return membersOf(workspace, teamId).map((pane) => pane.team.role);
}

/** The person at the page, asking the board of `workspace` about the tasks
 * of team `teamId`. */
export function personCaller(workspace: Workspace, teamId: string): BoardCaller {
  return { source: { workspace: workspace.id }, actor: { kind: "user" }, roster: teamRoster(workspace, teamId) };
}

/** The agent in `paneId`, asking its own team's board; null for a pane the
 * deck does not hold. */
export function agentCaller(workspaces: readonly Workspace[], paneId: string): AgentCaller | null {
  const workspace = findWorkspaceOfPane(workspaces, paneId);
  const pane = workspace?.panes.find((candidate) => candidate.id === paneId);
  if (!workspace || !pane) return null;
  const team = teamOfPane(workspace, pane);
  const role = pane.team.role;
  const actor: Actor = {
    kind: "agent",
    pane: pane.id,
    role,
    // The role its seat holds: the head of a role of one's own stands as
    // that role, and one whose role the catalog lost stands nowhere.
    standing: roleOfSeat(seatOf(pane))?.role.standing ?? null,
    teamId: team.id,
  };
  return {
    workspace,
    pane,
    team,
    source: { workspace: workspace.id, team: team.id, pane: pane.id },
    actor,
    roster: teamRoster(workspace, team.id),
  };
}
