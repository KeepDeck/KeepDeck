/**
 * Stopping a team, as the person asks for it: a confirm first — always, by
 * the person's decision, whatever its agents are doing — then the
 * orchestrator's team Suspend.
 *
 * The confirm is a TRANSACTION, like Archive: it holds the keyboard and sits
 * over every dialog. It names the members whom the team's Suspend would
 * take when it was asked for, and only those: one that comes up while it
 * stands is not stopped by a confirm that never named it. The words are read
 * live (`teamSuspendConfirmView`), so a member stopped elsewhere meanwhile
 * leaves the count, and a confirm left with nobody to stop — the team gone,
 * every member down — goes away instead of asking about nothing.
 */
import { useLayoutEffect, useRef, useState } from "react";
import { findTeam, findProjectByRef, membersOf, stillTaken, type Project } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import type { ProjectRef } from "../domain/projectInstance";
import type { AgentInfo } from "../domain/agents";
import { suspendResultText } from "../presentation/suspendWords";
import { teamSuspendConfirmView, type TeamSuspendConfirmView } from "../presentation/teamSuspendView";
import type { AgentOrchestrator } from "./agentOrchestrator";
import { membersNotTakenText, paneLabelsIn } from "../presentation/memberAnswersView";

export interface TeamSuspendFlow {
  /** The confirm standing, or null. */
  confirming: TeamSuspendConfirmView | null;
  request(projectId: string, teamId: string): boolean;
  confirm(): void;
  cancel(): void;
}

interface Asked {
  project: ProjectRef;
  teamId: string;
  /** Whom the Suspend would take when it was asked for. */
  named: readonly string[];
}

export function useTeamSuspendFlow(deps: {
  projects: Project[];
  /** The installed agents — what a member is named by when one is not
   * stopped. */
  agents: AgentInfo[];
  /** Live activity by pane — the tracker's snapshot. */
  activities: ReadonlyMap<string, PaneActivity>;
  teamActs: AgentOrchestrator["teamActs"];
  suspendTeam: AgentOrchestrator["suspendTeam"];
  /** Say the members the Suspend did not stop, and why. */
  onRefused(message: string): void;
}): TeamSuspendFlow {
  const [asked, setAsked] = useState<Asked | null>(null);
  // Reserve synchronously. Two commands may arrive before React commits the dialog.
  const pending = useRef<Asked | null>(null);
  const project = asked ? findProjectByRef(deps.projects, asked.project) : undefined;
  const team = project && asked ? findTeam(project, asked.teamId) : undefined;
  const acts = project && team ? deps.teamActs(project.id, team.id) : null;
  const shown = acts && asked ? stillTaken(acts.suspend, asked.named) : [];
  const confirming =
    project && team ? teamSuspendConfirmView(team, project.name, membersOf(project, team.id).length, shown, deps.activities) : null;
  // An empty dialog ends the request. A later wake must not resurrect it.
  useLayoutEffect(() => {
    if (asked && !confirming && pending.current === asked) {
      pending.current = null;
      setAsked(null);
    }
  }, [asked, confirming]);

  function dismiss() {
    if (!asked || pending.current !== asked) return false;
    pending.current = null;
    setAsked(null);
    return true;
  }
  return {
    confirming,
    request(projectId, teamId) {
      if (pending.current) return false;
      const target = deps.projects.find((candidate) => candidate.id === projectId);
      const named = target ? (deps.teamActs(projectId, teamId)?.suspend.take ?? []) : [];
      if (target && named.length > 0) {
        const next = { project: { id: target.id, instance: target.instance }, teamId, named };
        pending.current = next;
        setAsked(next);
        return true;
      }
      return false;
    },
    confirm() {
      if (!project || !team || !confirming || !dismiss()) return;
      // What the person CONFIRMED is what the dialog showed: the door judges
      // that scope again, and never widens it — a member that became
      // stoppable after the last render was not on the dialog. A member the
      // machine did not stop is said by name, never dropped.
      const labels = paneLabelsIn(deps.projects, deps.agents, project.id);
      void deps.suspendTeam(project.id, team.id, confirming.shown).then((answers) => {
        const refused = membersNotTakenText(answers, labels, suspendResultText);
        if (refused !== null) deps.onRefused(refused);
      });
    },
    cancel: dismiss,
  };
}
