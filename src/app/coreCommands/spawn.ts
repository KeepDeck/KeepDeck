import { CommandRefusal } from "../../presentation/commandFailure";
import { agentSupportsNew, agentSupportsYolo } from "../../domain/agents";
import type { CommandArgs, CommandRegistry, CommandSource } from "../../domain/commands";
import { findPane, findTeam, findWorkspaceByRef, teamFolder, WORKSPACE_GONE_MESSAGE, type Workspace } from "../../domain/deck";
import type { AgentDraft, IntentOutcome, Site } from "../../domain/lifecycle";
import { seatsOnTeam, type TeamSeat } from "../../domain/mail";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import { CONTROL_WORDS } from "../../presentation/agentControlWords";
import { MODEL_COMMAND_WORDS, modelAskedFor } from "../../presentation/modelCommandView";
import { spawnRefusalWords } from "../../presentation/rosterWords";
import { directoryUsers, sharedDirectoryChanged, sharedDirectoryRefusal, unavailableTarget } from "../../presentation/sharedDirectoryMessage";
import { teamBirth } from "../teamBirth";
import type { Asker } from "../../ipc/generated/shell/Asker";
import { checkTeamShare } from "../../ipc/lifecycle";
import { log } from "../../ipc/log";
import { inspectRepo } from "../../ipc/worktree";
import { nextYolo } from "../newAgentDefaults";
import { rawStr, requiredStr, str } from "./args";
import { managerOf } from "./control";
import { deliverTask } from "./deliverTask";
import { MODEL_ARGS, modelAsked, requireModel } from "./models";
import { refusedBy } from "./refused";
import type { CoreCommandDeps } from ".";
import { requireUnarchived, targetAgentType, targetTeam, targetWorkspace, worktreeAhead } from "./targets";

/**
 * Landing agents and teams: `team.create`, a new team with its first agent,
 * and `team.add`, an agent onto a team — the two doors onto the same
 * lifecycle intents the dialogs send. One module because they share the
 * recruit (the agent, its mode, the task, the landing and its refusals) and
 * only differ in HOW the pane lands. The ids of what they make are the
 * machine's, read from its answer.
 */
/** One description for the role both doors take: nobody picks it for the
 * agent, so the caller has to know what a team will accept. */
const ROLE_ARG = {
  name: "role",
  type: "string",
  required: true,
  description:
    "The role it takes on its team; nobody picks one for it. An address (impl-2) as it is, or a role (impl, peer) at its next free address — the address teammates write to, which is the role's pseudonym, not always its id: a role that heads the team is held at the head's address, and a role of the user's own may sit at a built-in's (deep-reviewer at reviewer-2). roles.list names every role and where it sits. A team with nobody on it takes a role that heads it, or a peer; a led team its working roles; a flat team more peers. Refused when taken, unknown, or a shape the team cannot have — and when your own role may not start it: that takes the manageAgents power, one that does not lead the team starts only roles that stand as it does, and none grants more than yours",
} as const;

/** The agent the pane runs. No ids are listed: the installed plugins are
 * the catalog, and a list written here would be the host naming agents. */
const AGENT_TYPE_ARG = {
  name: "agentType",
  type: "string",
  required: true,
  description: MODEL_COMMAND_WORDS.agentType,
} as const;

export function registerSpawnCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "createPane" | "createTeam" | "judgeSpawn" | "previewTeamTarget" | "models">,
): (() => void)[] {
  /**
   * That whoever calls may start an agent under `role` onto team `onto`,
   * which holds `held` — a new team's first, for null — or the catalog's
   * refusal, in its words. Asked before anything of the machine, so a
   * refused ask leaves nothing behind: by the role on the caller's seat,
   * read in Rust, beside the team's seats as they stand. A plugin acts for
   * the person; an outside call no pane holds starts nothing. Whoever was
   * judged is who asked: the member's draft carries it to its landing.
   */
  async function judged(source: CommandSource, onto: string | null, held: readonly TeamSeat[], role: string): Promise<Asker> {
    const asker = managerOf(source, deps.deck().workspaces);
    const refusal = await deps.judgeSpawn(asker, onto, held, role);
    if (refusal !== null) throw new CommandRefusal(spawnRefusalWords(refusal));
    return asker;
  }

  /**
   * What every create shares — the agent, its model and its mode, the pane
   * and its name, the task, the landing and its refusals — so the doors differ only
   * in HOW the pane lands: onto a team, or as a new team's first member.
   * What the person sees of it is not the door's: the step that seats it
   * lands it by who asked (stage/landing). `land` asks for it against the
   * LIVE workspace, since a repo inspect is an await the workspace can
   * close across, and checks it is still live before the machine is asked
   * anything. `folder` is where the agent's models are asked for, and
   * `judge` is asked again after that wait: whoever called may be gone by
   * then, or hold another role.
   */
  async function recruit(
    args: CommandArgs,
    source: CommandSource,
    paneName: string | undefined,
    folder: (ws: Workspace) => string,
    judge: (ws: Workspace) => Promise<Asker>,
    land: (asked: { current: Workspace; workspace: WorkspaceRef; pane: AgentDraft; live: () => Workspace }) => Promise<{ landed: IntentOutcome; joined?: string }>,
  ) {
    const deck = deps.deck();
    const agents = deps.agents();
    // Declared required — read as required, so a blank one is refused
    // instead of quietly meaning "the active workspace".
    const ws = targetWorkspace(deck, requiredStr(args, "workspace"));
    const workspace = { id: ws.id, instance: ws.instance };
    const live = (): Workspace => {
      const current = findWorkspaceByRef(deps.deck().workspaces, workspace);
      if (!current) throw new CommandRefusal(WORKSPACE_GONE_MESSAGE);
      // Archived across the await: refused like at the door.
      return requireUnarchived(current);
    };
    const agentRef = requiredStr(args, "agentType");
    const modelChoice = modelAsked(args, source);
    const agentType = targetAgentType(agents, agentRef);
    if (!agentSupportsNew(agents, agentType)) {
      throw new CommandRefusal(`agent type "${agentType}" does not support new sessions`);
    }
    // Before anything lands: a refusal leaves no team, seat or folder.
    if (modelChoice) {
      await requireModel(deps.models, { agent: agentType, workspace, cwd: folder(ws) }, modelChoice);
      await judge(live());
    }

    // An explicit answer wins; without one the global default reaches
    // this surface like every other creation path. Either way it is
    // gated on the resolved agent's support, so a caller cannot turn on
    // a mode the agent does not have.
    const asked = args.yolo;
    const yolo = (typeof asked === "boolean" ? asked : nextYolo()) && agentSupportsYolo(agents, agentType);
    // As resolved: the member's draft at the door writes it the way a pane
    // is kept.
    const pane: AgentDraft = { agentType, name: paneName, yolo, ...(modelChoice && { modelChoice }) };

    // Every refusal — a full team, a gone workspace, a held place, a role
    // that is taken or unknown — is said in the one spelling every door
    // uses: the machine and the deck decide, this door only tells.
    const { landed, joined } = await land({ current: live(), workspace, pane, live });
    if (landed.kind !== "accepted") throw refusedBy(landed);
    const id = landed.minted.panes[0];
    if (id === undefined) throw new CommandRefusal("the lifecycle made no agent");
    const current = live();
    const held = findPane([current], current.id, id);
    const teamId = held?.team.teamId ?? landed.minted.team ?? joined ?? null;

    const task = str(args, "task");
    // The pane's whole starting story on one line: which agent, where,
    // and — the part that matters for teams — whether anything will
    // open a turn on it. A recruit spawned with no task never has one,
    // so nothing it is told can ride a turn boundary.
    log.info("web:spawn", `${id}: ${agentType} in ${workspace.id} on ${teamId ?? "?"}, task ${task ? "scheduled" : "none"}`);
    if (task) void deliverTask(id, task);
    return {
      paneId: id,
      workspaceId: workspace.id,
      teamId,
      agentType,
      ...modelAskedFor(modelChoice),
      // The worktree ahead is the TEAM's, read off the pane as the deck
      // now holds it.
      worktree: held ? worktreeAhead(current, held) : null,
      task: task ? "scheduled" : "none",
    };
  }

  /** Where a team goes when nobody named a folder: a new worktree at the
   * machine's next free place in a repo workspace with a base folder, else
   * the workspace root. Mirrors the agent dialog's defaults. */
  async function freshSite(ws: Workspace): Promise<Site | null> {
    if (!ws.worktreeBaseDir) return null;
    const info = await inspectRepo(ws.cwd).catch(() => null);
    return info?.isRepo ? { kind: "new", place: null, base: null } : null;
  }

  return [
    registry.register({
      id: "team.create",
      title: `Create a team with its first agent. ${CONTROL_WORDS.needsToStart}`,
      args: [
        {
          name: "workspace",
          type: "string",
          required: true,
          description: "Workspace name or id",
        },
        {
          name: "name",
          type: "string",
          description: "The team's name — how people and teammates address it; \"Team N\" when omitted",
        },
        {
          name: "directory",
          type: "string",
          description:
            "Where the team runs: omitted, a NEW git worktree where the workspace can make one (a repo with a worktree base folder), else the workspace root; \"root\", the workspace folder itself; else an existing directory's path",
        },
        {
          name: "shared",
          type: "boolean",
          description:
            "Confirm sharing the directory and its branch with the teams and sessions shown in the previous refusal. For an occupied directory, also pass shareConfirmation from that refusal",
        },
        {
          name: "shareConfirmation",
          type: "string",
          description: "The confirmation value from the team.create refusal for this directory and its listed users. Pass it with shared: true after reviewing the directory and users",
        },
        ROLE_ARG,
        AGENT_TYPE_ARG,
        ...MODEL_ARGS,
        { name: "paneName", type: "string", description: "The first agent's pane name" },
        {
          name: "yolo",
          type: "boolean",
          description: "Run the first agent without permission prompts; omitted follows the global default",
        },
        { name: "task", type: "string", description: "Initial prompt, typed into the first agent once it starts" },
      ],
      /** A team is born with its first agent, seated under its role: the
       * team lands with it, or not at all. Its other members join it
       * through `team.add`, from the team itself.
       *
       * When a directory is in use, the refusal offers that checkout
       * and its users for explicit confirmation in the next call. */
      run: async (args, source) => {
        const name = str(args, "name");
        const directory = str(args, "directory");
        const role = requiredStr(args, "role");
        // A new team holds nobody.
        const judge = () => judged(source, null, [], role);
        await judge();
        const folder = (ws: Workspace) => (directory === undefined || directory === "root" ? ws.cwd : directory);
        const answer = await recruit(args, source, str(args, "paneName"), folder, judge, async ({ current, workspace, pane, live }) => {
          // Where a team goes when nobody names a folder is the host's
          // rule, the dialog's defaults: a new worktree where one can be
          // made, else the root — where a team already there still refuses
          // it by name, unless it is meant to share.
          const site: Site =
            directory === undefined
              ? ((await freshSite(current)) ?? { kind: "root" })
              : directory === "root"
                ? { kind: "root" }
                : { kind: "existing", cwd: directory };
          const birth = await teamBirth(live(), name ?? "", site, deps.previewTeamTarget);
          const selection = birth.kind === "ready"
            ? await checkTeamShare(birth.site, args.shared === true, rawStr(args, "shareConfirmation"))
            : birth;
          const asker = await judge();
          live();
          switch (selection.kind) {
            case "taken":
              throw new CommandRefusal(`a team called “${selection.name}” already exists here — name the new team otherwise`);
            case "refused":
            case "usageUnknown":
              throw new CommandRefusal(unavailableTarget(selection));
            case "targetChanged":
              throw new CommandRefusal(sharedDirectoryChanged);
            case "required":
              throw new CommandRefusal(sharedDirectoryRefusal(
                selection.checked, directoryUsers(deps.deck().workspaces, selection.users), selection.confirmation,
              ));
            case "allowed":
              return { landed: await deps.createTeam({ workspace, name: name ?? "", site: selection.site, member: { pane, role, asker: asker.kind } }) };
          }
        });
        // Read back rather than echoed: the name may be the auto one.
        const ws = deps.deck().workspaces.find((candidate) => candidate.id === answer.workspaceId);
        const team = ws && answer.teamId !== null ? findTeam(ws, answer.teamId) : undefined;
        return { ...answer, name: team?.name ?? name ?? null };
      },
    }),
    registry.register({
      id: "team.add",
      title: `Add an agent to a team, your own only when you are an agent. ${CONTROL_WORDS.needsToStart}`,
      args: [
        {
          name: "workspace",
          type: "string",
          required: true,
          description: "Workspace name or id",
        },
        {
          name: "team",
          type: "string",
          required: true,
          description: "Team id or name (see workspace.list teams) — an agent adds to its own team only",
        },
        AGENT_TYPE_ARG,
        ...MODEL_ARGS,
        { name: "name", type: "string", description: "Pane name" },
        ROLE_ARG,
        {
          name: "yolo",
          type: "boolean",
          description: "Run without permission prompts; omitted follows the global default",
        },
        { name: "task", type: "string", description: "Initial prompt, typed into the agent once it starts" },
      ],
      /** The agent runs where its team runs — a create still out included.
       * Sixteen on one team is the cap. */
      run: async (args, source) => {
        const role = requiredStr(args, "role");
        const ws = targetWorkspace(deps.deck(), requiredStr(args, "workspace"));
        const onto = targetTeam(ws, requiredStr(args, "team"));
        const team = onto.id;
        const judge = (current: Workspace) => judged(source, team, seatsOnTeam(current, team), role);
        const asker = await judge(ws);
        // The team as it is by then: its folder may have come meanwhile.
        const folder = (current: Workspace) => teamFolder(current, findTeam(current, team) ?? onto);
        return recruit(args, source, str(args, "name"), folder, judge, async ({ workspace, pane }) => ({
          landed: await deps.createPane({ workspace, pane, team, role, asker: asker.kind }),
          joined: team,
        }));
      },
    }),
  ];
}
