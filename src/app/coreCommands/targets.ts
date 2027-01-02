import { CommandRefusal } from "../../presentation/commandFailure";
/**
 * How a command finds what it acts on: the project it names or the active
 * one, the team it names in it, the pane whose id it gives, and the worktree
 * a recruit is heading for. Asked by every area of the core
 * set, answered once here — two copies of "the active project" had
 * already drifted before this existed.
 */
import type { AgentInfo } from "../../domain/agents";
import { resolvePaneRef, resolveTeamRef, resolveProjectRef } from "../../domain/commands";
import {
  findProject,
  type Pane,
  type Team,
  type Project,
  paneProvisioning,
} from "../../domain/deck";
import type { CommandDeck } from ".";

/** What a command that acts on an archived project is told. */
export function projectArchivedMessage(project: Pick<Project, "name">): string {
  return `project "${project.name}" is archived — nothing in it can be changed or started until your user restores it`;
}

/** Refuse a project that is archived — asked at the door, and again after
 * any await the door makes before it acts. */
export function requireUnarchived(project: Project): Project {
  if (project.archived) throw new CommandRefusal(projectArchivedMessage(project));
  return project;
}

/** The project a command acts on: the named one, else the active one.
 * An archived one is still FOUND — resolving by name stays unambiguous, and
 * the refusal names it — and then refused: nothing acts on an archive but
 * the person restoring it. */
export function targetProject(deck: CommandDeck, ref: string | undefined): Project {
  if (ref) {
    const resolved = resolveProjectRef(deck.projects, ref);
    if (!resolved.ok) throw new CommandRefusal(resolved.message);
    return requireUnarchived(resolved.value);
  }
  // Through the domain's by-id selector, whose own doc says it exists so callers
  // stop re-implementing this `find` — two of them had.
  const active = findProject(deck.projects, deck.activeId);
  if (!active) throw new CommandRefusal("no active project");
  return active;
}

/** The team a command acts on, named by id or name in the project it acts
 * on. Refused in the resolver's own words: a team that is not here is not
 * made here. */
export function targetTeam(project: Project, ref: string): Team {
  const resolved = resolveTeamRef(project, ref);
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
export function targetPane(project: Project, id: string): Pane {
  const pane = project.panes.find((candidate) => candidate.id === id);
  if (!pane) throw new CommandRefusal(`no agent has the pane id "${id}" in project "${project.name}" — project.list gives the ids`);
  return pane;
}

/** The pane a command brings in front of the person, by its id or by what
 * its header says. */
export function namedPane(agents: AgentInfo[], project: Project, ref: string): Pane {
  const resolved = resolvePaneRef(project, agents, ref);
  if (!resolved.ok) throw new CommandRefusal(resolved.message);
  return resolved.value;
}

/** The pane the person has selected, else the only one. For `pane.target`,
 * which tells it. No command acts on it unasked. */
export function selectedPane(deck: CommandDeck, project: Project): Pane {
  const selected = project.panes.find((p) => p.id === deck.viewOf(project.id).select);
  if (selected) return selected;
  if (project.panes.length === 1) return project.panes[0];
  // Told apart because the remedies differ: one is answered by naming a pane,
  // the other only by starting one. A project is born empty, so the second
  // is what a caller addressing a fresh project actually hits.
  if (project.panes.length === 0)
    throw new CommandRefusal(
      `project "${project.name}" has no agents — spawn one first`,
    );
  throw new CommandRefusal(`no agent selected in project "${project.name}"`);
}

/** The worktree a freshly recruited pane is heading for, as the recruit
 * answer reports it — or null once (or when) there is no create in flight. */
export function worktreeAhead(
  project: Project,
  pane: Pane,
): { path: string; branch: string | null } | null {
  const card = paneProvisioning(project, pane);
  return card ? { path: card.intent.path, branch: card.intent.branch ?? null } : null;
}
