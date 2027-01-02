/**
 * Spawn plans: what a pane will actually run.
 *
 * This door owns the three ways a plan is asked for — a start the lifecycle
 * machine asks for, a resume, a fork — and delegates the two halves they share: [`./plan`] builds one
 * through the agent's hook, [`./cache`] remembers it per pane.
 */
import type { ResumeOrigin } from "../../domain/agents";
import { seatOf } from "../../domain/mail";
import { launchRole } from "./role";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { ProjectRef } from "../../domain/projectInstance";
import { sameCommand } from "../lifecycleSnapshot";
import type { SpawnPlanContext } from "./plans";
import { type Pane, type Project, remoteEndpointOf, paneBranch } from "../../domain/deck";
import { log } from "../../ipc/log";
import {
  contributionSupportsFork,
  contributionSupportsResume,
} from "../../plugins/agents/implementation";
import type { AgentContribution, ForkPlanInput, ModelChoice } from "@keepdeck/plugin-api";
import type { InstalledPlugin } from "../../plugins/model/installed";
import type { Contribution } from "../../plugins/registries/contributions";
import type { PluginManager } from "../pluginManager";
import { buildAndCache, askedPlanOf } from "./cache";
import { buildPlan, findAgent, type DeclaredDiscard, type ForkScope, type PaneSpawnFacts } from "./plan";
import { errorMessage } from "@keepdeck/plugin-api";

export * from "./plans";
export type { ForkScope } from "./plan";
// Named, not a star: `resetPaneSpawnSpecs` is a test-only API (the cache is
// module-global state, which is the actual defect) and a star put it on the
// FEATURE's door, where every consumer could reach it. Tests import it from
// `./cache` directly, so the eventual removal touches one file.
export {
  bindPaneSpawnSpecSession,
  buildAndCache,
  dropPaneSpawnSpec,
  deliverContinuation,
  hasPaneSpawnSpec,
  isPaneSpawnSpecPending,
  markPaneResumeOrigin,
  peekPaneSpawnSpec,
  askedPlanOf,
  subscribeSpawnSpecs,
} from "./cache";
export type { AskedPlan } from "./cache";
export type {
  CwdArmAsk,
  DeclaredDiscard,
  McpAccess,
  McpAccessAsk,
  McpAccessTarget,
  PaneSpawnFacts,
  StagedSkillsViews,
} from "./plan";

/**
 * What launching a pane needs from the plugin side, and nothing more.
 *
 * Its own narrow port rather than a slice of the plugin manager: a slice
 * carried the whole host and every registry, which no test could build, so
 * every test built half of one and cast it — and a member the code began to
 * use was missing from the doubles without a word from the compiler.
 */
export interface SpawnPluginAccess {
  /** Every registered agent, with the plugin that registered it. */
  agents(): readonly Contribution<AgentContribution>[];
  /** The installed plugin with this id, if there is one. */
  installed(pluginId: string): InstalledPlugin | undefined;
  /** What this agent's CLI answers to `--version`, asked first if nobody
   * has; null when it cannot be asked or answered. */
  cliVersion(agentId: string): Promise<string | null>;
}

/** The plugin manager, seen through that port. */
export function spawnPluginAccess(
  plugins: Pick<PluginManager, "pluginHost" | "pluginRegistries" | "agentCliVersion">,
): SpawnPluginAccess {
  return {
    agents: () => plugins.pluginRegistries.agents.list(),
    installed: (pluginId) =>
      plugins.pluginHost.getInstalled().find((plugin) => plugin.manifest.id === pluginId),
    cliVersion: (agentId) => plugins.agentCliVersion(agentId),
  };
}


/** Build and cache an exclusive RESUME plan for an idle pane about to wake
 * or an exited pane the user explicitly restarts. Replaces any cached plan;
 * the generation reservation keeps a build begun before it from landing
 * over it.
 * `retry` marks the one allowed retry of the same conversation. */
export async function buildResumeSpec(
  plugins: SpawnPluginAccess,
  agentType: string,
  facts: PaneSpawnFacts,
  ctx: SpawnPlanContext,
  resumeId: string,
  origin: ResumeOrigin,
  retry = false,
  plan?: CommandId,
  stands?: () => boolean,
): Promise<boolean> {
  const agent = findAgent(plugins, agentType);
  if (!agent) return false; // unavailable — the card keeps the pane idle
  if (!contributionSupportsResume(agent.entry)) {
    log.warn(
      "web:agents",
      `${agentType}: cannot resume ${facts.paneId} — plugin has no resume.plan hook`,
    );
    return false;
  }
  return buildAndCache(
    facts.paneId,
    () =>
      buildPlan(plugins, agent, facts, ctx, {
        kind: "resume",
        sessionId: resumeId,
        origin,
        retry,
      }),
    plan && { command: plan, cwd: facts.cwd, continued: true, ...(stands && { stands }) },
  );
}

/** What a plan the machine asked for came to: built and delivered for its
 * command; no agent to build it; an agent that cannot resume; a build that
 * failed; or one a later build or a drop overtook. */
/** What came of a start plan's build: a failed one with its why, the
 * hook's own words — none when nothing was asked of a hook. */
export type StartPlanBuilt = "ready" | "unavailable" | "unsupported" | "superseded" | { failed: string | null };

/** Build `facts.paneId`'s plan for the machine's command `plan`: fresh, on
 * the model of `choice` when one is asked for, or resuming a conversation.
 * Ready only once it is built and delivered for that command, with nothing
 * overtaking it in between and the command still standing. A throwing hook is
 * the build's failure, said in the log. */
export async function buildStartPlan(
  plugins: SpawnPluginAccess,
  agentType: string,
  facts: PaneSpawnFacts,
  ctx: SpawnPlanContext,
  resume: { sessionId: string; origin: ResumeOrigin; retry: boolean } | null,
  choice: ModelChoice | null,
  plan: CommandId,
  stands: () => boolean,
): Promise<StartPlanBuilt> {
  const agent = findAgent(plugins, agentType);
  if (!agent) return "unavailable";
  if (resume && !contributionSupportsResume(agent.entry)) return "unsupported";
  try {
    await buildAndCache(facts.paneId, () => buildPlan(plugins, agent, facts, ctx, resume ? { kind: "resume", ...resume } : { kind: "spawn", ...(choice && { choice }) }), { command: plan, cwd: facts.cwd, stands });
  } catch (error) {
    const why = errorMessage(error);
    log.error("web:agents", `${facts.paneId} plan build failed: ${why}`);
    return { failed: why };
  }
  return sameCommand(askedPlanOf(facts.paneId)?.command ?? null, plan) ? "ready" : "superseded";
}

/** Build and cache a FORK plan for a pane about to be minted: the agent's
 * `fork.plan` performs its store surgery, then fills how the forked session
 * spawns. The fork's own (new) session id is reported by the spawned CLI's
 * reporter like any fresh spawn. The source id remains as `forkOf` so the
 * host can baseline the cloned transcript once the new id is bound.
 *
 * Answers the scaffolding the surgery declared — what the lifecycle removes
 * once the fork's session binds or when the fork rolls back — whether or not
 * the plan was still wanted when it landed: what was made exists either way.
 * Rejects when the agent cannot fork, or its hook threw. */
export async function buildForkSpec(
  plugins: SpawnPluginAccess,
  agentType: string,
  facts: PaneSpawnFacts,
  ctx: SpawnPlanContext,
  fork: Pick<ForkPlanInput, "sessionId" | "sourceCwd" | "transcriptPath"> & { preparation?: ForkScope },
  plan?: CommandId,
  stands?: () => boolean,
): Promise<DeclaredDiscard> {
  const agent = findAgent(plugins, agentType);
  if (!agent) throw new Error(`no installed plugin provides ${agentType}`);
  if (!contributionSupportsFork(agent.entry)) {
    throw new Error(`${agentType} cannot fork a session — its plugin has no fork.plan hook`);
  }
  // A throwing hook PROPAGATES (mirroring resume): the recipes throw
  // precise, fail-loud diagnostics for store-layout drift, and muting them
  // into a boolean left the caller a generic message and a double log line.
  let declared: DeclaredDiscard = { plugin: agent.pluginId, onceStarted: [], ifNeverStarted: [] };
  await buildAndCache(facts.paneId, async () => {
    const built = await buildPlan(plugins, agent, facts, ctx, { kind: "fork", ...fork });
    if (built.discard) declared = built.discard;
    return built;
  }, plan && { command: plan, cwd: facts.cwd, continued: true, ...(stands && { stands }) });
  return declared;
}

/** What the plan of `pane`, a pane on the deck, is built from in `cwd`: its
 * project's life, its branch and mode, the asks it is handed — and the
 * remote it runs on, when it does, so its plan is never a local one. */
export function paneSpawnFacts(
  project: Project,
  pane: Pane,
  cwd: string,
  asks: Pick<PaneSpawnFacts, "stagedSkills" | "mcpAccess" | "armCwd">,
): PaneSpawnFacts {
  const projectRef: ProjectRef = { id: project.id, instance: project.instance };
  const endpoint = remoteEndpointOf(pane);
  return {
    paneId: pane.id,
    project: projectRef,
    cwd,
    branch: paneBranch(project, pane),
    ...launchRole(seatOf(pane)),
    yolo: pane.yolo,
    ...asks,
    ...(endpoint !== null ? { target: { kind: "nativeServer" as const, endpoint } } : {}),
  };
}
