import { CommandRefusal } from "../../presentation/commandFailure";
/**
 * How a command finds what it acts on: the workspace it names or the active
 * one, the team it names in it, the pane whose id it gives, and the worktree
 * a recruit is heading for. Asked by every area of the core
 * set, answered once here — two copies of "the active workspace" had
 * already drifted before this existed.
 */
import type { AgentInfo } from "../../domain/agents";
import { resolvePaneRef, resolveTeamRef, resolveWorkspaceRef } from "../../domain/commands";
import {
  findWorkspace,
  type Pane,
  type Team,
  type Workspace,
  paneProvisioning,
} from "../../domain/deck";
import type { CommandDeck } from ".";

/** What a command that acts on an archived workspace is told. */
export function workspaceArchivedMessage(ws: Pick<Workspace, "name">): string {
  return `workspace "${ws.name}" is archived — nothing in it can be changed or started until your user restores it`;
}

/** Refuse a workspace that is archived — asked at the door, and again after
 * any await the door makes before it acts. */
export function requireUnarchived(ws: Workspace): Workspace {
  if (ws.archived) throw new CommandRefusal(workspaceArchivedMessage(ws));
  return ws;
}

/** The workspace a command acts on: the named one, else the active one.
 * An archived one is still FOUND — resolving by name stays unambiguous, and
 * the refusal names it — and then refused: nothing acts on an archive but
 * the person restoring it. */
export function targetWorkspace(deck: CommandDeck, ref: string | undefined): Workspace {
  if (ref) {
    const resolved = resolveWorkspaceRef(deck.workspaces, ref);
    if (!resolved.ok) throw new CommandRefusal(resolved.message);
    return requireUnarchived(resolved.value);
  }
  // Through the domain's by-id selector, whose own doc says it exists so callers
  // stop re-implementing this `find` — two of them had.
  const active = findWorkspace(deck.workspaces, deck.activeId);
  if (!active) throw new CommandRefusal("no active workspace");
  return active;
}

/** The team a command acts on, named by id or name in the workspace it acts
 * on. Refused in the resolver's own words: a team that is not here is not
 * made here. */
export function targetTeam(ws: Workspace, ref: string): Team {
  const resolved = resolveTeamRef(ws, ref);
  if (!resolved.ok) throw new CommandRefusal(resolved.message);
  return resolved.value;
}

/** The agent a command names by its id. */
export function targetAgentType(agents: readonly AgentInfo[], agentType: string): string {
  if (!agents.some((agent) => agent.id === agentType)) throw new CommandRefusal(`unknown agent type "${agentType}"`);
  return agentType;
}

/** The pane a command acts on, by its id alone. An agent sets its own title,
 * so a title could lead a stop or a close to another one. */
export function targetPane(ws: Workspace, id: string): Pane {
  const pane = ws.panes.find((candidate) => candidate.id === id);
  if (!pane) throw new CommandRefusal(`no agent has the pane id "${id}" in workspace "${ws.name}" — workspace.list gives the ids`);
  return pane;
}

/** The pane a command brings in front of the person, by its id or by what
 * its header says. */
export function namedPane(agents: AgentInfo[], ws: Workspace, ref: string): Pane {
  const resolved = resolvePaneRef(ws, agents, ref);
  if (!resolved.ok) throw new CommandRefusal(resolved.message);
  return resolved.value;
}

/** The pane the person has selected, else the only one. For `pane.target`,
 * which tells it. No command acts on it unasked. */
export function selectedPane(deck: CommandDeck, ws: Workspace): Pane {
  const selected = ws.panes.find((p) => p.id === deck.viewOf(ws.id).select);
  if (selected) return selected;
  if (ws.panes.length === 1) return ws.panes[0];
  // Told apart because the remedies differ: one is answered by naming a pane,
  // the other only by starting one. A workspace is born empty, so the second
  // is what a caller addressing a fresh workspace actually hits.
  if (ws.panes.length === 0)
    throw new CommandRefusal(
      `workspace "${ws.name}" has no agents — spawn one first`,
    );
  throw new CommandRefusal(`no agent selected in workspace "${ws.name}"`);
}

/** The worktree a freshly recruited pane is heading for, as the recruit
 * answer reports it — or null once (or when) there is no create in flight. */
export function worktreeAhead(
  ws: Workspace,
  pane: Pane,
): { path: string; branch: string | null } | null {
  const card = paneProvisioning(ws, pane);
  return card ? { path: card.intent.path, branch: card.intent.branch ?? null } : null;
}
