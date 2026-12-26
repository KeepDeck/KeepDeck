import { cleanAutoTitle, type TitleAgent } from "../../domain/deck";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGroupOf } from "../../ipc/generated/usage/UsageGroupOf";
import type { WorkspaceIdentity } from "../../ipc/generated/usage/WorkspaceIdentity";
import { formatDays } from "../format";
import { groupModelNames, provenanceWords, shortSession, type GroupName } from "./statsNames";
import { wholeName, workspaceKey } from "./workspaceNames";

/** What naming the core's groups takes of the page. */
export interface GroupNaming {
  /** The workspaces' names (`workspaceNames`), by `workspaceKey`. */
  workspaces: ReadonlyMap<string, GroupName>;
  /** The agents, for what each puts in front of its terminal titles. */
  agents: readonly TitleAgent[];
  /** The last day of the figures: dates leave its year out. */
  today: string;
}

type Of<K extends UsageGroupOf["kind"]> = Extract<UsageGroupOf, { kind: K }>;

/** What to call each of the `groups` that stand in one list. Where a name
 * alone would be ambiguous there, what tells it apart stands beside it. */
export function groupNames(groups: readonly UsageGroup[], naming: GroupNaming): (group: UsageGroup) => GroupName {
  const modelName = groupModelNames(groups);
  const teams = groups.flatMap(({ of }) => (of.kind === "team" ? [of] : []));
  return (group) => {
    const { of } = group;
    switch (of.kind) {
      case "workspace":
        return naming.workspaces.get(workspaceKey(of.identity)) ?? { name: of.name, source: null };
      case "team":
        return teamName(of, teams, naming);
      case "agent":
        return { name: of.agent, source: null };
      case "model":
      case "unknownModel":
        return modelName(group);
      case "session":
        return sessionName(of, naming);
    }
  };
}

/** A team stands beside its workspace, for its name is only unique inside
 * one, and not always there: two of one name also say when each was used. */
function teamName(team: Of<"team">, teams: readonly Of<"team">[], naming: GroupNaming): GroupName {
  const twin = teams.some((other) => other !== team && other.name === team.name && other.name !== null && workspaceKey(other.workspace.identity) === workspaceKey(team.workspace.identity));
  const beside = [
    placeName(team.workspace.identity, team.workspace.name, naming),
    twin ? formatDays(team.first, team.last, "to", naming.today) : null,
    provenanceWords(team.provenance),
  ];
  return { name: team.name ?? (team.team.kind === "none" ? "No team" : "Team unknown"), source: beside.filter((part) => part !== null).join(" · ") };
}

/** A session goes by its pane's name, without what its agent decorates it
 * with, else by its own id; beside it where it ran and by which agent. */
function sessionName(session: Of<"session">, naming: GroupNaming): GroupName {
  const glyphs = naming.agents.find((agent) => agent.id === session.agent)?.titleGlyphs;
  return {
    name: cleanAutoTitle(session.name ?? undefined, glyphs) ?? shortSession(session.id),
    source: `${placeName(session.workspace, session.workspaceName, naming)} · ${session.agent}`,
  };
}

/** By the name the ledger has where the list does not have the workspace. */
function placeName(workspace: WorkspaceIdentity, inLedger: string, { workspaces }: GroupNaming): string {
  const known = workspaces.get(workspaceKey(workspace));
  return known === undefined ? inLedger : wholeName(known);
}
