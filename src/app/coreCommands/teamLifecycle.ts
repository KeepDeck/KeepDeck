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
import { targetTeam, targetWorkspace } from "./targets";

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
    description: "Team id or name (see workspace.list teams)",
  } as const;
  const WORKSPACE = {
    name: "workspace",
    type: "string",
    description: "Workspace name or id; the active one when omitted",
  } as const;

  /** The workspace and team a call names — where every tool here starts. */
  const named = (args: CommandArgs) => {
    const ws = targetWorkspace(deps.deck(), str(args, "workspace"));
    const team = targetTeam(ws, requiredStr(args, "team"));
    return { ws, team };
  };

  /** The team a command controls, once its caller may. */
  const controlledTeam = (args: CommandArgs, source: CommandSource) =>
    controlled(deps, source, () => {
      const { ws, team } = named(args);
      return { ws, team, teamId: team.id };
    });

  return [
    registry.register({
      id: "team.enter",
      title: "Open a team on the stage — its workspace on screen, its agents laid out",
      args: [TEAM, WORKSPACE],
      run: (args) => {
        const { ws, team } = named(args);
        deps.activateTeam(ws.id, team.id);
        return { workspaceId: ws.id, teamId: team.id };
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
            "The new name; refused when another team in the workspace already answers to it",
        },
        WORKSPACE,
      ],
      run: (args) => {
        const { ws, team } = named(args);
        const name = requiredStr(args, "name");
        // Refused in words: the deck's own rename answers a taken name with
        // the same array, and an agent cannot see a silent no-op — it keeps
        // addressing a team by a name it never got.
        if (teamNameTaken(ws, name, team.id)) {
          throw new CommandRefusal(`a team called “${name}” already exists here — pick another name`);
        }
        deps.deck().renameTeam(ws.id, team.id, name);
        return { workspaceId: ws.id, teamId: team.id, name };
      },
    }),
    registry.register({
      id: "team.retry",
      title: `Retry a team's failed worktree create — the card's Retry. ${CONTROL_WORDS.needs}`,
      args: [TEAM, WORKSPACE],
      run: async (args, source) => {
        const { ws, team } = await controlledTeam(args, source);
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
        // already running, an archived workspace.
        const outcome = await deps.retryProvisioning(ws.id, team.id);
        if (outcome.kind !== "accepted") throw refusedBy(outcome);
        return {
          workspaceId: ws.id,
          teamId: team.id,
          worktree: { path: location.intent.path, branch: location.intent.branch ?? null },
        };
      },
    }),
    registry.register({
      id: "team.suspend",
      title: `Suspend a team's running members and report each request. ${CONTROL_WORDS.needs}`,
      args: [TEAM, WORKSPACE],
      run: async (args, source) => {
        const { ws, team, asker } = await controlledTeam(args, source);
        if (asker.kind === "user") {
          const confirming = deps.requestSuspendTeam(ws.id, team.id);
          return { workspaceId: ws.id, teamId: team.id, confirming };
        }
        const take = deps.teamActs(ws.id, team.id)?.suspend.take ?? [];
        const members = await deps.suspendTeam(ws.id, team.id, take);
        return { workspaceId: ws.id, teamId: team.id, members };
      },
    }),
    registry.register({
      id: "team.resume",
      title: `Resume eligible stopped members of a team and report each request. ${CONTROL_WORDS.needs}`,
      args: [TEAM, WORKSPACE],
      run: async (args, source) => {
        const { ws, team } = await controlledTeam(args, source);
        const members = await deps.resumeTeam(ws.id, team.id);
        return { workspaceId: ws.id, teamId: team.id, members };
      },
    }),
    registry.register({
      id: "team.disband",
      title: `Disband a team: end every agent on it and remove the team. The answer names its folder and says whether it is kept. ${CONTROL_WORDS.needs}`,
      args: [TEAM, WORKSPACE, { name: "deleteWorktree", type: "boolean", description: CONTROL_WORDS.deleteWorktree }],
      run: async (args, source) => {
        const { ws, team, asker, still } = await controlledTeam(args, source);
        const named = { workspaceId: ws.id, teamId: team.id, name: team.name };
        if (asker.kind === "user") {
          deps.requestDisbandTeam(ws.id, team.id);
          return { ...named, confirm: "dialog" };
        }
        const offer = await deps.previewClose({ kind: "disband", workspace: ws.id, team: team.id, consent: NOTHING });
        still();
        if (offer.refusal !== null) throw new CommandRefusal(refusalText(offer.refusal));
        const consent = consentTo(offerOf(offer), args.deleteWorktree === true);
        const outcome = await deps.close({ kind: "team", workspace: { id: ws.id, instance: ws.instance }, teamId: team.id, consent });
        if (outcome.kind !== "accepted") throw refusedBy(outcome);
        // A failed create left no folder to speak of.
        const { location } = team;
        const path = location.kind === "attached" ? location.cwd : createIsOut(location) ? location.intent.path : null;
        return { ...named, disbanding: true, agents: consent.stops, folder: path && { path, kept: offerSize(consent) === 0 } };
      },
    }),
  ];
}
