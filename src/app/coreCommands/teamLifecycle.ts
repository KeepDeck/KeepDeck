import { CommandRefusal } from "../../presentation/commandFailure";
import type { CommandArgs, CommandRegistry, CommandSource } from "../../domain/commands";
import { createFailed, createIsOut, teamNameTaken } from "../../domain/deck";
import { CONTROL_WORDS } from "../../presentation/agentControlWords";
import { refusalText } from "../../presentation/lifecycleWords";
import { offerSize } from "../closing/closingTarget";
import { consentTo, NOTHING, offerOf } from "../closing/consent";
import { requiredStr, str } from "./args";
import { controlled } from "./control";
import type { CoreCommandDeps } from ".";
import { refusedBy } from "./refused";
import { targetTeam, targetProject } from "./targets";

/**
 * A team's life after it is born: `team.enter`, `team.rename`, `team.retry`
 * and `team.disband` — the acts the stage card offers, as tools. Landing a
 * team or an agent is `./spawn`'s; this module owns nothing a card cannot
 * do, and each tool wraps the owner the card already calls, so a person and
 * an agent reach one behaviour through one door. A person's call for a
 * destructive one opens the dialog. An agent's acts at once: its role is the
 * permission.
 */
export function registerTeamLifecycleCommands(
  registry: CommandRegistry,
  deps: Pick<
    CoreCommandDeps,
    "deck" | "activateTeam" | "requestDisbandTeam" | "requestSuspendTeam" | "teamActs" | "suspendTeam" | "close" | "previewClose" | "resumeTeam" | "retryProvisioning" | "judgeControl"
  >,
): (() => void)[] {
  const TEAM = {
    name: "team",
    type: "string",
    required: true,
    description: "Team id or name (see project.list teams)",
  } as const;
  const PROJECT = {
    name: "project",
    type: "string",
    description: "Project name or id; the active one when omitted",
  } as const;

  /** The project and team a call names — where every tool here starts. */
  const named = (args: CommandArgs) => {
    const project = targetProject(deps.deck(), str(args, "project"));
    const team = targetTeam(project, requiredStr(args, "team"));
    return { project, team };
  };

  /** The team a command controls, once its caller may. */
  const controlledTeam = (args: CommandArgs, source: CommandSource) =>
    controlled(deps, source, () => {
      const { project, team } = named(args);
      return { project, team, teamId: team.id };
    });

  return [
    registry.register({
      id: "team.enter",
      title: "Open a team on the stage — its project on screen, its agents laid out",
      args: [TEAM, PROJECT],
      run: (args) => {
        const { project, team } = named(args);
        deps.activateTeam(project.id, team.id);
        return { projectId: project.id, teamId: team.id };
      },
    }),
    registry.register({
      id: "team.rename",
      title: "Rename a team — the name people and teammates address it by",
      args: [
        TEAM,
        {
          name: "name",
          type: "string",
          required: true,
          description:
            "The new name; refused when another team in the project already answers to it",
        },
        PROJECT,
      ],
      run: (args) => {
        const { project, team } = named(args);
        const name = requiredStr(args, "name");
        // Refused in words: the deck's own rename answers a taken name with
        // the same array, and an agent cannot see a silent no-op — it keeps
        // addressing a team by a name it never got.
        if (teamNameTaken(project, name, team.id)) {
          throw new CommandRefusal(`a team called “${name}” already exists here — pick another name`);
        }
        deps.deck().renameTeam(project.id, team.id, name);
        return { projectId: project.id, teamId: team.id, name };
      },
    }),
    registry.register({
      id: "team.retry",
      title: `Retry a team's failed worktree create — the card's Retry. ${CONTROL_WORDS.needs}`,
      args: [TEAM, PROJECT],
      run: async (args, source) => {
        const { project, team } = await controlledTeam(args, source);
        const location = team.location;
        // Only a FAILED create is retried: one still running would be
        // issued twice, and a team that already runs has nothing to make.
        // Both are said, because the card shows Retry only when it applies
        // and an agent sees no card — asked through the domain's own two
        // questions, the same ones the card's rim and the roster ask.
        if (createIsOut(location)) {
          throw new CommandRefusal(
            `team "${team.name}" has nothing to retry — its worktree is still being created`,
          );
        }
        if (!createFailed(location) || location.kind !== "provisioning") {
          throw new CommandRefusal(
            `team "${team.name}" has nothing to retry — it is not waiting on a worktree create`,
          );
        }
        // The machine has the last word: a team being closed, a retry
        // already running, an archived project.
        const outcome = await deps.retryProvisioning(project.id, team.id);
        if (outcome.kind !== "accepted") throw refusedBy(outcome);
        return {
          projectId: project.id,
          teamId: team.id,
          worktree: { path: location.intent.path, branch: location.intent.branch ?? null },
        };
      },
    }),
    registry.register({
      id: "team.suspend",
      title: `Suspend a team's running members and report each request. ${CONTROL_WORDS.needs}`,
      args: [TEAM, PROJECT],
      run: async (args, source) => {
        const { project, team, asker } = await controlledTeam(args, source);
        if (asker.kind === "user") {
          const confirming = deps.requestSuspendTeam(project.id, team.id);
          return { projectId: project.id, teamId: team.id, confirming };
        }
        const take = deps.teamActs(project.id, team.id)?.suspend.take ?? [];
        const members = await deps.suspendTeam(project.id, team.id, take);
        return { projectId: project.id, teamId: team.id, members };
      },
    }),
    registry.register({
      id: "team.resume",
      title: `Resume eligible stopped members of a team and report each request. ${CONTROL_WORDS.needs}`,
      args: [TEAM, PROJECT],
      run: async (args, source) => {
        const { project, team } = await controlledTeam(args, source);
        const members = await deps.resumeTeam(project.id, team.id);
        return { projectId: project.id, teamId: team.id, members };
      },
    }),
    registry.register({
      id: "team.disband",
      title: `Disband a team: end every agent on it and remove the team. The answer names its folder and says whether it is kept. ${CONTROL_WORDS.needs}`,
      args: [TEAM, PROJECT, { name: "deleteWorktree", type: "boolean", description: CONTROL_WORDS.deleteWorktree }],
      run: async (args, source) => {
        const { project, team, asker, still } = await controlledTeam(args, source);
        const named = { projectId: project.id, teamId: team.id, name: team.name };
        if (asker.kind === "user") {
          deps.requestDisbandTeam(project.id, team.id);
          return { ...named, confirm: "dialog" };
        }
        const offer = await deps.previewClose({ kind: "disband", project: project.id, team: team.id, consent: NOTHING });
        still();
        if (offer.refusal !== null) throw new CommandRefusal(refusalText(offer.refusal));
        const consent = consentTo(offerOf(offer), args.deleteWorktree === true);
        const outcome = await deps.close({ kind: "team", project: { id: project.id, instance: project.instance }, teamId: team.id, consent });
        if (outcome.kind !== "accepted") throw refusedBy(outcome);
        // A failed create left no folder to speak of.
        const { location } = team;
        const path = location.kind === "attached" ? location.cwd : createIsOut(location) ? location.intent.path : null;
        return { ...named, disbanding: true, agents: consent.stops, folder: path && { path, kept: offerSize(consent) === 0 } };
      },
    }),
  ];
}
