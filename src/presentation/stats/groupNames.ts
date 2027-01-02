import { cleanAutoTitle, type TitleAgent } from "../../domain/deck";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGroupOf } from "../../ipc/generated/usage/UsageGroupOf";
import type { ProjectIdentity } from "../../ipc/generated/usage/ProjectIdentity";
import { formatDays } from "../format";
import { groupModelNames, provenanceWords, shortSession, type GroupName } from "./statsNames";
import { wholeName, projectKey } from "./projectNames";

/** What naming the core's groups takes of the page. */
export interface GroupNaming {
  /** The projects' names (`projectNames`), by `projectKey`. */
  projects: ReadonlyMap<string, GroupName>;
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
      case "project":
        return naming.projects.get(projectKey(of.identity)) ?? { name: of.name, source: null };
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

/** A team stands beside its project, for its name is only unique inside
 * one, and not always there: two of one name also say when each was used. */
function teamName(team: Of<"team">, teams: readonly Of<"team">[], naming: GroupNaming): GroupName {
  const twin = teams.some((other) => other !== team && other.name === team.name && other.name !== null && projectKey(other.project.identity) === projectKey(team.project.identity));
  const beside = [
    placeName(team.project.identity, team.project.name, naming),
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
    source: `${placeName(session.project, session.projectName, naming)} · ${session.agent}`,
  };
}

/** By the name the ledger has where the list does not have the project. */
function placeName(project: ProjectIdentity, inLedger: string, { projects }: GroupNaming): string {
  const known = projects.get(projectKey(project));
  return known === undefined ? inLedger : wholeName(known);
}
