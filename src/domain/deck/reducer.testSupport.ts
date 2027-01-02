import { idleReadsAsStopped, suspensionWriteBlock } from "./panes";
import { createProjectInstance } from "../projectInstance";
import { initialDeckState, type DeckState } from "./reducer";
import { findTeam, membersOf, type Team, type TeamActs } from "./teams";
import type { Project } from "./projects";

/** A team on the project root, named after its id. */
export const team = (id: string): Team => ({
  id,
  name: id,
  location: { kind: "attached", cwd: "/tmp" },
});

/** A project whose panes are all on ONE team, on its root — every agent
 * is on a team, and this is the shape most of the view's transitions are
 * asked about, since a highlight only ever lives inside an open team. Each
 * pane's role is its own id: unique, which is all the reducer asks of a
 * role. */
export const teamedProject = (
  id: string,
  paneIds: string[],
  teamId = "team-1",
): Project => ({
  id,
  instance: createProjectInstance(),
  name: id,
  folders: [{ id: "root", path: "/tmp" }],
  worktreeBaseDir: null,
  teams: [team(teamId)],
  panes: paneIds.map((paneId) => ({
    id: paneId,
    agentType: "claude",
    team: { teamId, role: paneId, roleId: null },
  })),
});

/** The same project on its root team, named after the project. */
export const project = (id: string, paneIds: string[]): Project =>
  teamedProject(id, paneIds, `team-${id}`);

export const deckState = (partial: Partial<DeckState>): DeckState => ({
  ...initialDeckState,
  ...partial,
});

/** Menu fixtures for local panes. Lifecycle decides actual eligibility. */
export const teamActsIn =
  (projects: readonly Project[], facts: { blocked?(id: string): boolean; suspending?(id: string): boolean } = {}) =>
  (projectId: string, teamId: string): TeamActs | null => {
    const project = projects.find((candidate) => candidate.id === projectId);
    if (!project || !findTeam(project, teamId)) return null;
    const acts: TeamActs = { suspend: { take: [], skip: [] }, resume: { take: [], skip: [] }, gates: null };
    for (const pane of membersOf(project, teamId)) {
      const blocked = facts.blocked?.(pane.id) ?? false;
      const down = idleReadsAsStopped(pane.idle, blocked);
      const refusal = facts.suspending?.(pane.id) ? "in-flight" : down ? "stopped" : suspensionWriteBlock(project, pane);
      if (refusal) acts.suspend.skip.push(refusal);
      else acts.suspend.take.push(pane.id);
      if (down && !blocked) acts.resume.take.push(pane.id);
      else acts.resume.skip.push(blocked ? "blocked" : "running");
    }
    return acts;
  };
