/**
 * Who asks a board, as its doors take it: the writer as the app knows it
 * (`WriteSource`), who asks (`BoardAsker`), and the roster of the team the
 * ask is about. This is the one builder, for the person's page and the
 * agents' commands alike. It reads the deck and decides nothing: an agent
 * is named by its seat, and what the role there may do on the board is the
 * role catalog's to say, in Rust — never the page's.
 */
import { findWorkspaceOfPane, membersOf, teamOfPane, type Pane, type Team, type Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import { seatOf } from "../../domain/mail";
import type { BoardAsker } from "../../ipc/generated/shell/BoardAsker";

export interface BoardCaller {
  source: WriteSource;
  asker: BoardAsker;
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
  return { source: { workspace: workspace.id }, asker: { kind: "user" }, roster: teamRoster(workspace, teamId) };
}

/** The agent in `paneId`, asking its own team's board; null for a pane the
 * deck does not hold. */
export function agentCaller(workspaces: readonly Workspace[], paneId: string): AgentCaller | null {
  const workspace = findWorkspaceOfPane(workspaces, paneId);
  const pane = workspace?.panes.find((candidate) => candidate.id === paneId);
  if (!workspace || !pane) return null;
  const team = teamOfPane(workspace, pane);
  return {
    workspace,
    pane,
    team,
    source: { workspace: workspace.id, team: team.id, pane: pane.id },
    // The seat whole — the role beside the address included — so the head
    // of a role of one's own is judged as that role.
    asker: { kind: "agent", seat: seatOf(pane), teamId: team.id },
    roster: teamRoster(workspace, team.id),
  };
}
