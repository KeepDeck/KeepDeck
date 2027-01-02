import type { AgentInfo } from "../../domain/agents";
import type { CommandRegistry } from "../../domain/commands";
import type { PaneActivity } from "../../domain/status";
import type { AgentLifecycle, Project } from "../../domain/deck";
import type { ProjectRef } from "../../domain/projectInstance";
import type { IntentOutcome, ResumeOutcome, SuspendResult } from "../../domain/lifecycle";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Preview } from "../../ipc/generated/lifecycle/Preview";
import type { ControlRefusal } from "../../ipc/generated/roles/ControlRefusal";
import type { Seat } from "../../ipc/generated/roles/Seat";
import type { SpawnRefusal } from "../../ipc/generated/roles/SpawnRefusal";
import type { Asker } from "../../ipc/generated/shell/Asker";
import type { AgentOrchestrator, CreatePaneRequest, CreateTeamRequest } from "../agentOrchestrator";
import type { McpLibrary } from "../mcpLibrary";
import type { ReportedModel } from "../paneModels";
import type { SkillsLibrary } from "../skillsLibrary";
import type { Deck } from "../useDeck";
import { registerMcpCommands } from "./mcp";
import { registerModelCommands, type ModelsPort } from "./models";
import { registerPaneCommands } from "./panes";
import { registerRoleCommands, type RoleCommandPort } from "./roles";
import { registerSkillsCommands } from "./skills";
import { registerSpawnCommands } from "./spawn";
import { registerSurfaceCommands } from "./surfaces";
import { registerTeamLifecycleCommands } from "./teamLifecycle";
import { registerProjectCommands } from "./projects";

/** The deck as the commands use it: what is open and selected, and the few
 * moves a command makes on it directly — everything that lands or closes an
 * agent goes through its own dep below. */
export type CommandDeck = Pick<
  Deck,
  "projects" | "activeId" | "viewOf" | "selectProject" | "renameTeam"
>;

/**
 * The deck's core command set — what any invoker (voice, MCP, hotkeys, a
 * future palette) can do to the deck through the command registry. The plain
 * application controller registers once; accessors read the current store and
 * current UI port for every invocation. This is the STATIC registration
 * lifecycle; feature-gated command sets have their own register/dispose
 * lifecycle. The split is deliberate: a feature toggle must not re-register
 * or tear down the core set.
 */
export interface CoreCommandDeps {
  deck(): CommandDeck;
  agents(): AgentInfo[];
  /** What a pane's agent is doing, when anything reports for it.
   *
   * The roster carries it because the deck can SEE this from outside and a
   * session cannot see it at all. An agent that has to ask a teammate "are
   * you done yet?" spends a turn, waits for a reply, and pays for both — so
   * every question the host can already answer belongs in the answer it
   * gives for free. */
  activityOf(paneId: string): PaneActivity | undefined;
  /** Whether a pane's agent is running at all — the orchestrator's answer.
   * `activityOf` speaks only for a running one; a pane whose agent is down
   * reported nothing, and the roster said nothing about why. */
  reachOf(paneId: string): AgentLifecycle | null;
  /** What the agent in the pane's present process last said `sessionId` runs
   * on. */
  reportedModelOf(paneId: string, sessionId: string): ReportedModel | undefined;
  /** Show a pane to the person, select it and hand keyboard input to its
   * live terminal — the person's "show", the one a tray chip makes: for a
   * call the person makes through a plugin (the voice). */
  showPane(projectId: string, paneId: string): void;
  /** Bring a pane into view for an agent's ask, select it and hand keyboard
   * input to its live terminal — the reveal agent.focus and pane.write
   * have always made, for a call from an agent's pane. */
  revealPane(projectId: string, paneId: string): void;
  /** Open the close-confirm flow for a person's call — voice goes through
   * the same dialog as ⌘W, so the destructive step keeps its human
   * confirmation. */
  requestCloseAgent(projectId: string, paneId: string, label: string): void;
  /** Close at once, with the consent given: an agent's call. */
  close: AgentOrchestrator["close"];
  /** What the machine would end and may delete for a close, or why it would
   * refuse it now. */
  previewClose(intent: Intent): Promise<Preview>;
  /** Stop an agent, keeping its pane — the same flow as ⇧⌘W. Resolves to
   * whether it is being suspended, or why not. */
  stopAgent(project: ProjectRef, paneId: string): Promise<IntentOutcome>;
  restartAgent: AgentOrchestrator["restart"];
  suspendAgent(projectId: string, paneId: string): Promise<SuspendResult>;
  /** Ask for a stopped agent back — the same gesture as its card's Resume,
   * reporting what it did. */
  resumeAgent(projectId: string, paneId: string): Promise<ResumeOutcome>;
  resumeTeam: AgentOrchestrator["resumeTeam"];
  /** Edit a project — the same door the settings form and the rename
   * use, so the lifecycle hears every edit. */
  updateProject: AgentOrchestrator["updateProject"];
  /** Land a new agent pane, worktree create and all — the same entry point
   * the agent dialog uses, so a spawn asked for by voice or MCP goes
   * through the same sequence as one asked for by hand. */
  createPane(request: CreatePaneRequest): Promise<IntentOutcome>;
  /** Make a team that holds a directory — the same door "+ Team" goes
   * through, so a team asked for by voice or MCP is born the way one asked
   * for by hand is; asked for there, with its first member seated as it
   * lands. */
  createTeam(request: CreateTeamRequest): Promise<IntentOutcome>;
  /** Whether `asker` may start an agent under `role` onto team `onto`,
   * which holds `held` — or as the first of a new team, for null: the role
   * catalog's refusal, or null when it may. Asked before either door above
   * is. */
  judgeSpawn(asker: Asker, onto: string | null, held: readonly Seat[], role: string): Promise<SpawnRefusal | null>;
  /** Whether `asker` may control `team` and the agents on it: the role
   * catalog's refusal, or null when it may. Every command that controls one
   * asks it through `controlled`. */
  judgeControl(asker: Asker, team: string): Promise<ControlRefusal | null>;
  /** The models each agent offers, for the doors above and `agent.models`. */
  models: ModelsPort;
  /** Existing worktrees selectable by path, or null if the read is no longer valid. */
  mcpWorktrees(project: Project): Promise<string[] | null>;
  /** Resolve the command's directory against its original project. */
  previewMcpTeam(project: Project, directory: string): Promise<import("../../ipc/generated/lifecycle/McpTeamSite").McpTeamSite>;
  /** Put the person inside a team — its project on screen, the team open
   * on the stage — the operation a team card performs. */
  activateTeam(projectId: string, teamId: string): void;
  /** Open the disband-confirm flow for a person's call — the dialog the card's Disband opens,
   * worktree offer and all, so the destructive step keeps its human
   * confirmation the way `requestCloseAgent` does. */
  requestDisbandTeam(projectId: string, teamId: string): void;
  requestSuspendTeam(projectId: string, teamId: string): boolean;
  /** Whom a team's Suspend would take now. */
  teamActs: AgentOrchestrator["teamActs"];
  suspendTeam: AgentOrchestrator["suspendTeam"];
  /** Re-issue a team's failed worktree create — the card's Retry — and
   * hand back what the machine said. */
  retryProvisioning(projectId: string, teamId: string): Promise<IntentOutcome>;
  /** Open the settings dialog; `sectionId` lands it on a specific section
   * (a plugin's `plugin:<id>`), null on the first. Answers whether it opened:
   * a command arrives with no button to have been disabled, so it asks the
   * same "may another dialog open?" gate the UI does, and a refusal that
   * reported success would leave the caller believing a surface is up. */
  openSettings(sectionId: string | null): boolean;
  /** Open the global usage-statistics surface. Same refusal contract as
   * [`openSettings`]. */
  openUsage(): boolean;
  /** The shared skills library, for the `skills.*` set (see `./skills`). */
  skills: SkillsLibrary;
  /** The MCP-server library, for the `mcp.*` set (see `./mcp`). */
  mcpLibrary: McpLibrary;
  /** The role catalog, for the `roles.*` set (see `./roles`). */
  roles: RoleCommandPort;
}

/**
 * Register the core commands; returns the combined unregister.
 *
 * One area per module — projects, panes, landing agents and teams, a
 * team's life after that, surfaces, and the two libraries — each taking
 * only the slice of the deps it uses. This file composes them and holds
 * nothing else, so an area can grow without the whole set growing with it.
 */
export function registerCoreCommands(
  registry: CommandRegistry,
  deps: CoreCommandDeps,
): () => void {
  const disposers = [
    ...registerProjectCommands(registry, deps),
    ...registerPaneCommands(registry, deps),
    ...registerSpawnCommands(registry, deps),
    ...registerModelCommands(registry, deps),
    ...registerTeamLifecycleCommands(registry, deps),
    ...registerSurfaceCommands(registry, deps),
    ...registerSkillsCommands(registry, { deck: deps.deck, skills: deps.skills }),
    ...registerMcpCommands(registry, { deck: deps.deck, library: deps.mcpLibrary }),
    ...registerRoleCommands(registry, { deck: deps.deck, roles: deps.roles }),
  ];
  return () => {
    for (const dispose of disposers) dispose();
  };
}
