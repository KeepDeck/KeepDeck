import { agentSupportsNew, agentSupportsYolo } from "../../domain/agents";
import type { CommandArgs, CommandRegistry } from "../../domain/commands";
import { findPane, findTeam, findWorkspaceByRef, WORKSPACE_GONE_MESSAGE, type Workspace } from "../../domain/deck";
import type { AgentDraft, IntentOutcome, Site } from "../../domain/lifecycle";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import { sharedDirectoryRefusal } from "../sharedDirectoryMessage";
import { teamBirthBlock } from "../teamBirth";
import { log } from "../../ipc/log";
import { inspectRepo } from "../../ipc/worktree";
import { nextAgentType, nextYolo } from "../newAgentDefaults";
import { requiredStr, str } from "./args";
import { deliverTask } from "./deliverTask";
import { refusedBy } from "./refused";
import type { CoreCommandDeps } from ".";
import { requireUnarchived, targetTeam, targetWorkspace, worktreeAhead } from "./targets";

/**
 * Landing agents and teams: `agent.spawn`, `team.create`, `team.add` — the
 * three doors onto the same lifecycle intents the dialogs send. One module
 * because they share the recruit (the agent, its mode, the task, the
 * landing and its refusals) and only differ in WHERE the pane asks to land.
 * The ids of what they make are the machine's, read from its answer.
 */
/** One description for the role both doors take: nobody picks it for the
 * agent, so the caller has to know what a team will accept. */
const ROLE_ARG = {
  name: "role",
  type: "string",
  required: true,
  description:
    "The role it takes on its team, and the address teammates write to; nobody picks one for it. An address (impl-2) as it is, or a role (impl, peer) at its next free address — a role that heads the team is held at the head's address. A team with nobody on it takes a role that heads it, or a peer; a led team its working roles; a flat team more peers. Refused when taken, unknown, or a shape the team cannot have",
} as const;

/** The agent the pane runs. No ids are listed: the installed plugins are
 * the catalog, and a list written here would be the host naming agents. */
const AGENT_TYPE_ARG = {
  name: "agentType",
  type: "string",
  description:
    "An installed agent's id, as workspace.list shows a pane's agentType; omitted, the agent the workspace used last, else the default agent",
} as const;

export function registerSpawnCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "createPane" | "createTeam" | "teamsIn">,
): (() => void)[] {
  /**
   * What every create shares — the agent and its mode, the pane and its
   * name, the task, the landing and its refusals, the selection — so the
   * doors differ only in HOW the pane lands: onto a team, or as a new
   * team's first member. `land` asks for it against the LIVE workspace,
   * since a repo inspect is an await the workspace can close across, and
   * checks it is still live before the machine is asked anything.
   */
  async function recruit(
    args: CommandArgs,
    paneName: string | undefined,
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
      if (!current) throw new Error(WORKSPACE_GONE_MESSAGE);
      // Archived across the await: refused like at the door.
      return requireUnarchived(current);
    };
    const requested = str(args, "agentType");
    if (requested && !agents.some((a) => a.id === requested))
      throw new Error(`unknown agent type "${requested}"`);
    const agentType = requested ?? nextAgentType(agents, ws);
    // No agent at all — none installed, or the catalog not loaded yet:
    // refused before anything is asked of the machine, so nothing is left
    // behind and the caller can retry once there is one.
    if (agentType === null) {
      throw new Error("no agent available: install or enable an agent plugin, or pass agentType");
    }
    if (!agentSupportsNew(agents, agentType)) {
      throw new Error(`agent type "${agentType}" does not support new sessions`);
    }

    // An explicit answer wins; without one the global default reaches
    // this surface like every other creation path. Either way it is
    // gated on the resolved agent's support, so a caller cannot turn on
    // a mode the agent does not have.
    const asked = args.yolo;
    const yolo = (typeof asked === "boolean" ? asked : nextYolo()) && agentSupportsYolo(agents, agentType);
    // As resolved: the member's draft at the door writes it the way a pane
    // is kept.
    const pane: AgentDraft = { agentType, name: paneName, yolo };

    // Every refusal — a full team, a gone workspace, a held place, a role
    // that is taken or unknown — is said in the one spelling every door
    // uses: the machine and the deck decide, this door only tells.
    const { landed, joined } = await land({ current: live(), workspace, pane, live });
    if (landed.kind !== "accepted") throw refusedBy(landed);
    const id = landed.minted.panes[0];
    if (id === undefined) throw new Error("the lifecycle made no agent");
    const current = live();
    deps.deck().selectWorkspace(workspace.id);
    deps.deck().selectPane(workspace.id, id);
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
      id: "agent.spawn",
      title: "Start an agent — on a new team of its own, or on `team`",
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
          description:
            "Team id or name to join (see workspace.list teams); omitted, the agent gets a team of its own — a new worktree in a repo workspace with a base folder, else the workspace root",
        },
        AGENT_TYPE_ARG,
        { name: "name", type: "string", description: "Pane name" },
        ROLE_ARG,
        {
          name: "yolo",
          type: "boolean",
          description:
            "Run without permission prompts; omitted follows the global default",
        },
        {
          name: "task",
          type: "string",
          description: "Initial prompt, typed into the agent once it starts",
        },
      ],
      /** The compatibility door: with a `team`, the same as `team.add`;
       * without, a team made for the pane under an auto name — a worktree
       * of its own when the workspace can make one, else the root's team.
       * Answers the team the agent landed on either way. */
      run: (args) =>
        recruit(args, str(args, "name"), async ({ current, workspace, pane, live }) => {
          const ref = str(args, "team");
          // The role rides to the landing as asked: whether it is one the
          // deck knows and free on the team is the landing's one rule.
          const role = requiredStr(args, "role");
          const team = ref !== undefined ? targetTeam(current, ref).id : undefined;
          const site = team === undefined ? await freshSite(current) : null;
          // Closed, replaced or archived across the await: refused before
          // the machine is asked for anything.
          live();
          return { landed: await deps.createPane({ workspace, pane, role, ...(team !== undefined && { team }), ...(site !== null && { site }) }), joined: team };
        }),
    }),
    registry.register({
      id: "team.create",
      title: "Create a team with its first agent",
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
            "Make the team even though another team already works in that directory — both run on the same files and branch. Without it, an occupied directory is refused and names its team",
        },
        ROLE_ARG,
        AGENT_TYPE_ARG,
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
       * A directory a team already works in is refused by DEFAULT, naming
       * that team: two teams in one directory run on the same files and
       * branch. Teams may still share one — the "+ Team" door asks the
       * person and takes "create anyway" — so an agent that means it says
       * so with `shared`. A name a team here answers to is refused either
       * way. */
      run: async (args) => {
        const name = str(args, "name");
        const directory = str(args, "directory");
        const role = requiredStr(args, "role");
        const answer = await recruit(args, str(args, "paneName"), async ({ current, workspace, pane, live }) => {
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
          const block = await teamBirthBlock({ ws: live(), workspaces: deps.deck().workspaces, name: name ?? "", site, teamsIn: deps.teamsIn });
          if (block?.kind === "taken") throw new Error(`a team called “${block.name}” already exists here — name the new team otherwise`);
          // Whose the directory is, named — which a bare refusal could not.
          // `shared` is the agent saying what the dialog asks the person:
          // both teams work in the one directory, deliberately.
          if (block?.kind === "shared" && args.shared !== true) throw new Error(sharedDirectoryRefusal(block.holder));
          live();
          return { landed: await deps.createTeam({ workspace, name: name ?? "", site, member: { pane, role } }) };
        });
        // Read back rather than echoed: the name may be the auto one.
        const ws = deps.deck().workspaces.find((candidate) => candidate.id === answer.workspaceId);
        const team = ws && answer.teamId !== null ? findTeam(ws, answer.teamId) : undefined;
        return { ...answer, name: team?.name ?? name ?? null };
      },
    }),
    registry.register({
      id: "team.add",
      title: "Add an agent to a team",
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
          description: "Team id or name (see workspace.list teams)",
        },
        AGENT_TYPE_ARG,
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
      run: (args) =>
        recruit(args, str(args, "name"), async ({ current, workspace, pane }) => {
          const team = targetTeam(current, requiredStr(args, "team")).id;
          return { landed: await deps.createPane({ workspace, pane, team, role: requiredStr(args, "role") }), joined: team };
        }),
    }),
  ];
}
