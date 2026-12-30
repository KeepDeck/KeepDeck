/**
 * Building ONE plan: the agent hook that fills in argv and env, and the host
 * facts that are not the hook's to decide (staged skills in, bridge arming
 * out).
 */
import {
  type AgentContribution,
  type ForkPlanInput,
  type ForkPreparation,
  type McpServerSpec,
  type ModelChoice,
  type SpawnArmOutput,
  type SpawnPlanInput,
  type SpawnPlanOutput,
  errorMessage,
} from "@keepdeck/plugin-api";
import { joinsMcpLibrary, type ResumeOrigin, type UnconnectedLaunch } from "../../domain/agents";
import {
  BRIDGE_ENV,
  BRIDGE_PROTOCOL_VERSION,
  type SpawnPlan,
  type SpawnPlanContext,
} from "./plans";
import { servicePreparation } from "../../ipc/session";
import { log } from "../../ipc/log";
import { execCovers } from "../../plugins/capabilities/execCovers";
import { mintBridgeToken } from "../ids";
import { postbackCount } from "../postbacks";
import { peekPaneSpawnSpec } from "./cache";
import type { SpawnPluginAccess } from "./index";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { CwdArmRequest } from "../worktrees";
import { routeMcp } from "./routeMcp";
import { agentSummary } from "../agentSummary";

/** The host facts this consumer needs from a spawning MCP feature. Structural
 * on purpose: the feature's richer object remains assignable without making
 * this plan builder import the feature module. */
export interface McpAccess {
  /** Each server with what the pane's environment must carry for it — the
   * values its spec only NAMES, kept off argv by design. One entry, so that
   * dropping a server here drops its values with it. */
  entries: { spec: McpServerSpec; env: [string, string][]; workspace?: string; oauth?: string }[];
}

export interface McpAccessTarget {
  agentType: string;
  cwd: string;
  workspaceId: string;
  /** The pane's secret, or null for a pane with no bridge. */
  client: string | null;
}

export type McpAccessAsk = (target: McpAccessTarget) => Promise<McpAccess>;

/** The staged views this consumer needs from the worktree owner. */
export interface StagedSkillsViews {
  dir: string;
  skills: { name: string; content: string }[];
}

/** The pane-side facts a plan is built from — the hook input's shape minus
 * the resume session (that arrives with the resume request, not the pane). */
export interface PaneSpawnFacts extends SpawnPlanInput {
  /** Assignment used to render the instructions. Kept on the host. */
  roleId?: string | null;
  /** This workspace's staged shared skills, resolved by whoever owns the
   * worktrees — asked for here, never computed here. Absent = this build has
   * no skills source and the hook input stays sparse.
   *
   * Named apart from the hook input's own `skills` (which carries the resolved
   * views) because this is the QUESTION, not the answer. */
  stagedSkills?: () => Promise<StagedSkillsViews | null>;
  /** This pane's MCP access, asked for the same way and for the same reason:
   * the answer moves (the transport toggles, the user's set changes), so it
   * is a QUESTION the build asks, not a value the caller carries.
   *
   * It answers with BOTH halves — the servers for the hook and the on-disk
   * delivery for a CLI that takes none — because only this build knows when
   * the plan is settled enough to write anything. */
  mcpAccess?: McpAccessAsk;
  /** Where the plantings an agent's plugin declares for this cwd
   * (`arm.plan`) are put — after the plan is settled, like the MCP delivery,
   * and for the same reason. Absent = this build plants nothing. */
  armCwd?: CwdArmAsk;
}

/** Plant one plugin's complete set in a pane's cwd, and say what could not
 * be planted, under the agent's name — nothing, once the plan it is for no
 * longer `stands`. Never rejects: a planting that failed costs the pane what
 * it was for, never its process. */
export type CwdArmAsk = (agentId: string, request: CwdArmRequest, stands?: () => boolean, command?: CommandId) => Promise<void>;

/**
 * One built plan, and the on-disk half it still owes.
 *
 * The two are separate because "is this plan settled?" has TWO halves and
 * this module can only see one. It knows the hook did not throw; the CACHE
 * knows whether the build's generation still holds, and a build invalidated
 * mid-flight is discarded. Writing here would plant a config for a plan
 * nobody kept. So the write is handed to whoever installs the plan — see
 * [`buildAndCache`].
 */
export interface BuiltPlan {
  plan: SpawnPlan;
  /** Plant what the agent's plugin declared for the pane's cwd (`arm.plan`)
   * — nothing, once the plan no longer `stands`. Never rejects — a planting
   * that failed costs the pane what it was for, never its process. */
  deliver(stands?: () => boolean, command?: CommandId, cwd?: string): Promise<void>;
  /** What a fork plan declared its scaffolding to be — absent for any other
   * plan. Data, never an act: the lifecycle removes it, as the plugin, once
   * the fork's session binds or when the fork rolls back. */
  discard?: DeclaredDiscard;
}

/** A fork's scaffolding, as its plugin declared it: what goes once the
 * launch is bound (and on any rollback), and what goes only by a rollback —
 * the copy itself. Paths of the plugin's own store. */
export interface DeclaredDiscard {
  plugin: string;
  onceStarted: string[];
  ifNeverStarted: string[];
}

/**
 * The pane's environment, assembled in the order of who owns what. A
 * library server's variables come FIRST so the plugin's own and the host's
 * bridge variable win over them: those carry the pane's identity and config,
 * and a server whose file names `PATH` or the plugin's config variable must
 * not displace them for the whole pane. The PTY applies pairs last-wins.
 */
function paneEnv(
  agentId: string,
  mcpEnv: [string, string][],
  pluginEnv: [string, string][],
  bridge: [string, string][],
): [string, string][] {
  const owned = new Set([...pluginEnv, ...bridge].map(([name]) => name));
  for (const [name] of mcpEnv) {
    if (owned.has(name)) {
      log.warn(
        "web:agents",
        `${agentId}: an MCP server sets ${name}, which the pane already owns — the pane's value wins`,
      );
    }
  }
  return [...mcpEnv, ...pluginEnv, ...bridge];
}

/**
 * The bare argv of this agent: what its own binary is started with when the
 * plugin's plan is not used — because `spawn.plan` threw, or because an
 * external plugin's plan named a program its manifest does not cover. Both
 * are the same launch, so both carry what the plugin declared as its floor
 * (`bare.plan`), and nothing when it declared none. Which flags those are is
 * the plugin's knowledge; the host only applies them — its arguments and
 * whether they start the CLI in YOLO, nothing else of what the floor wrote
 * (the contract says why). A floor that throws is
 * logged and costs the launch its floor, not its pane.
 */
async function bareFloor(
  entry: AgentContribution,
  input: SpawnPlanInput,
): Promise<{ args: string[]; yolo: boolean }> {
  const none = { args: [], yolo: false };
  const floor = entry.hooks["bare.plan"];
  if (typeof floor !== "function") return none;
  const output: SpawnPlanOutput = { command: entry.detect.bin, args: [], env: [] };
  try {
    await floor(input, output);
  } catch (e) {
    log.warn(
      "web:agents",
      `${entry.id} bare.plan failed — bare launch with no arguments: ${errorMessage(e)}`,
    );
    return none;
  }
  return { args: output.args, yolo: output.yolo === true };
}

/** One line per launch: whether it was asked for YOLO and whether it starts
 * in it — so a pane that came up without the YOLO its request carried is
 * found in the log by the launch that dropped it (task-576). */
function logLaunchYolo(paneId: string, agentId: string, kind: string, asked: boolean, started: boolean): void {
  log.info(
    "web:agents",
    `${paneId}: ${kind} plan for ${agentId} — YOLO ${asked ? "asked" : "not asked"}, ${started ? "starts in it" : "starts without it"}`,
  );
}

async function paneBridge(paneId: string, ctx: SpawnPlanContext) {
  // Bridge arming is host business: reporters read this var; hooks only
  // make the CLI load a reporter. Armed whenever the bridge exists.
  //
  // The token is PER PANE, not per build: a rebuild while the pane's
  // process is alive (observed: a double-revive rebuilding the resume
  // plan) must keep the one that process was given. The door counts the
  // secret its session was registered with whatever the plan says, but the
  // plan would then name a secret no process holds, and the tail lane —
  // which follows a pane while its plan's token stands — would re-arm for
  // nothing. Every path that RETIRES a process drops the spec first
  // (`dropPaneSpawnSpec` — restart, suspend, close), so a genuinely new
  // process still gets a fresh token, and the dead one's dies with its
  // session.
  const token = ctx.bridgeDir
    ? (peekPaneSpawnSpec(paneId)?.token ?? mintBridgeToken())
    : null;
  // The pane's OWN directory under this run's, created before the agent is,
  // so a reporter watches where it was told and never has to know the layout.
  // A failure here disarms the bridge for this spawn rather than arming it
  // with a path that does not exist — an agent that cannot be reached is
  // recoverable, one looking reachable and not being is not.
  const paneDir: { dir: string } | { error: string } | null = token
    ? await ctx.paneBridgeDir(paneId).then(
        (dir) => ({ dir }),
        (e: unknown) => ({ error: errorMessage(e) }),
      )
    : null;
  // The address is REQUIRED, not additive. It was additive at protocol 1,
  // when a reporter that had never heard of `url` fell back to writing a file
  // — that lane is gone, so a pane armed without an address would run its
  // whole life reporting into nowhere and looking alive doing it. Arming
  // nothing says so instead.
  //
  // The door's socket, whole: the deck's own path for it, which a reporter
  // carries byte for byte rather than assembles.
  const bridge: [string, string][] =
    token && paneDir && "dir" in paneDir && paneDir.dir && ctx.bridgeSocket
      ? [
          [
            BRIDGE_ENV,
            JSON.stringify({
              v: BRIDGE_PROTOCOL_VERSION,
              dir: paneDir.dir,
              pane: paneId,
              token,
              socket: ctx.bridgeSocket,
            }),
          ],
        ]
      : [];
  let failure: UnconnectedLaunch | undefined;
  if (!bridge.length) {
    failure = paneDir && "error" in paneDir && ctx.bridgeSocket
      ? { cause: "pane-dir-failed", error: paneDir.error }
      : { cause: "bridge-down" };
  }
  return { token, bridge, failure };
}

export interface ForkScope extends ForkPreparation {
  onFinish(release: () => Promise<void>): void;
}

async function prepareService(plugin: string, scope: ForkScope): Promise<ForkPreparation> {
  const { handoff, cancelled, onRollback } = scope;
  await servicePreparation(plugin, handoff, true);
  scope.onFinish(() => servicePreparation(plugin, handoff, false));
  return { handoff, cancelled, onRollback };
}

/** What a plan is FOR — fresh spawn, resume, or fork. Resume/fork carry
 * their session facts; the hook that runs is the variant's. */
type PlanVariant =
  | { kind: "spawn"; choice?: ModelChoice }
  | {
      kind: "resume";
      sessionId: string;
      origin: ResumeOrigin;
      retry?: boolean;
    }
  | { kind: "fork"; sessionId: string; sourceCwd: string; transcriptPath?: string; preparation?: ForkScope };

/** Only an ordinary fresh local launch may fall back to bare. Continuing a
 * session, targeting a remote, requiring a managed service or starting on a
 * chosen model must preserve what was asked for even when the hook fails. */
export async function buildPlan(
  plugins: SpawnPluginAccess,
  agent: { entry: AgentContribution; pluginId: string },
  facts: PaneSpawnFacts,
  ctx: SpawnPlanContext,
  variant: PlanVariant = { kind: "spawn" },
): Promise<BuiltPlan> {
  const { entry, pluginId } = agent;
  const { paneId } = facts;
  const owner = plugins.installed(pluginId);
  if (!facts.target && !owner && entry.hooks["service.connect"]) {
    throw new Error(`${pluginId} is no longer available to start its shared server.`);
  }
  const connect = !facts.target && owner?.source === "builtin" ? entry.hooks["service.connect"] : undefined;
  const cliVersion = await plugins.cliVersion(entry.id);
  const output: SpawnPlanOutput = {
    // Prefilled with the detected command; a hook may override (null = the
    // user's shell).
    command: entry.detect.bin,
    args: [],
    env: [],
    envDefaults: [],
  };
  // Staged shared skills are a host fact like the bridge — but delivered as
  // hook INPUT, because loading them is per-CLI dialect (a flag here, an env
  // var there), and dialects are exactly what hooks own. WHICH skills is the
  // worktree manager's answer: this only asks.
  const skills = facts.stagedSkills ? await facts.stagedSkills() : null;
  // The pane's one way to be known to the deck, so it is settled before
  // anything that speaks through it is asked for. A launch that needs a
  // managed service has no lesser mode to fall back to.
  const armed = await paneBridge(paneId, ctx);
  if (connect && armed.failure) {
    const why = armed.failure.cause === "pane-dir-failed"
      ? `Could not prepare the pane directory. ${armed.failure.error}`
      : "The KeepDeck bridge is unavailable. Wait for KeepDeck to finish starting and retry.";
    throw new Error(`${entry.id} cannot start a connected terminal. ${why}`);
  }
  // Asked alongside the skills, and delivered the same way: WHICH servers is
  // the MCP owner's answer, and how a CLI is told about them is the hook's.
  // An empty set leaves the input sparse — a hook must not have to tell
  // "nothing to inject" apart from "this host is too old to say".
  const access: McpAccess | null = facts.mcpAccess
    ? await facts.mcpAccess({
        agentType: entry.id,
        cwd: facts.cwd,
        workspaceId: facts.workspace.id,
        client: armed.failure ? null : armed.token,
      })
    : null;
  // The plugin renders every server it is handed — on argv, or in a file it
  // declares for the cwd: every plugin the host loads takes every arm.
  const { injected, library, withheld } = routeMcp(access?.entries ?? [], {
    bridge: !armed.failure,
    managed: !!connect,
    joined: joinsMcpLibrary(agentSummary(owner ? [owner] : [], pluginId, entry).features),
    remote: !!facts.target,
  });
  if (withheld.length > 0) {
    log.warn("web:mcp", `pane ${paneId} starts without ${withheld.join(", ")}: the target cannot use the local KeepDeck bridge`);
  }
  const mcpServers = injected.map((item) => item.spec);
  // Owed by every plan, the bare one included: a file-fed CLI reads its
  // servers from its cwd whatever argv it was given, and their values live
  // nowhere but here.
  const mcpEnv = injected.flatMap((item) => item.env);
  /** Owed by every exit that produces a plan, and by none that throws: a
   * rejected resume or fork must plant nothing. */
  const deliver = armCwd;
  const base: SpawnPlanInput = {
    ...(connect && { serviceOperation: variant.kind === "spawn"
      ? { kind: "start" as const }
      : { kind: variant.kind, id: variant.sessionId } }),
    paneId,
    workspace: facts.workspace,
    cwd: facts.cwd,
    ...(facts.branch ? { branch: facts.branch } : {}),
    ...(facts.yolo ? { yolo: true } : {}),
    ...(skills ? { skills } : {}),
    ...(mcpServers.length > 0 ? { mcp: { servers: mcpServers } } : {}),
    ...(facts.target ? { target: facts.target } : {}),
    ...(cliVersion ? { cliVersion } : {}),
  };
  /** What the agent's plugin plants in this cwd, asked once the plan is
   * settled. Never for a REMOTE pane: its agent's directory is on the remote
   * host, and a planting here would be a file nothing reads. A hook that
   * throws plants nothing new and takes nothing back — the earlier set stays,
   * which is the safer of the two wrongs. */
  async function armCwd(stands?: () => boolean, command?: CommandId, cwd = facts.cwd): Promise<void> {
    const hook = entry.hooks["arm.plan"];
    if (facts.target || !facts.armCwd || typeof hook !== "function") return;
    const arms: SpawnArmOutput = { cwd: [] };
    try {
      await hook({ ...base, cwd }, arms);
    } catch (e) {
      log.warn("web:agents", `${entry.id} arm.plan failed — the cwd keeps what it had: ${errorMessage(e)}`);
      return;
    }
    if (stands && !stands()) return;
    await facts.armCwd(
      entry.id,
      {
        pluginId,
        workspaceId: facts.workspace.id,
        cwd,
        arms: arms.cwd,
        skillsDir: skills?.dir ?? null,
      },
      stands,
      command,
    );
  }
  if (
    variant.kind === "spawn" &&
    facts.target &&
    typeof entry.hooks["spawn.plan"] !== "function"
  ) {
    throw new Error(
      `${entry.id}: remote target requires a spawn.plan implementation`,
    );
  }
  // A model is chosen for a new local conversation only.
  const choice = variant.kind === "spawn" && !facts.target ? variant.choice : undefined;
  // Only launch hooks see the role and the model. The shared cwd and bare
  // fallback receive the original input even after a failure.
  const launch: SpawnPlanInput = {
    ...base,
    ...(facts.role && { role: facts.role }),
    ...(choice && { modelChoice: choice }),
  };
  // For a CLI that forgets part of it. Nobody asks for it now, so the plan
  // answers for no model.
  const lastModel = variant.kind !== "spawn" && !facts.target ? await ctx.lastModel(entry.id, variant.sessionId) : undefined;
  // A fork can modify the session store. Check the plugin's prerequisites
  // before allowing any such hook to run.
  if (connect) await entry.hooks["service.validate"]?.(launch);
  try {
    if (variant.kind === "resume") {
      await entry.hooks["resume.plan"]?.(
        { ...launch, sessionId: variant.sessionId, ...(lastModel && { lastModel }) },
        output,
      );
    } else if (variant.kind === "fork") {
      const input: ForkPlanInput = {
        ...launch,
        sessionId: variant.sessionId,
        sourceCwd: variant.sourceCwd,
        ...(lastModel && { lastModel }),
        ...(connect && variant.preparation && { preparation: await prepareService(pluginId, variant.preparation) }),
        ...(variant.transcriptPath !== undefined && {
          transcriptPath: variant.transcriptPath,
        }),
      };
      await entry.hooks["fork.plan"]?.(input, output);
    } else {
      await entry.hooks["spawn.plan"]?.(launch, output);
    }
  } catch (e) {
    if (variant.kind !== "spawn" || facts.target || connect || choice) throw e;
    const error = errorMessage(e);
    log.warn("web:agents", `${entry.id} spawn.plan failed — bare spawn: ${error}`);
    // A bare spawn still RUNS the CLI, so the file-fed half is still owed: a
    // CLI that reads its cwd does so whatever argv it was given, and skipping
    // the write would cost exactly the panes whose hook failed. What
    // goes through the deck does not work there: a bare launch carries no
    // bridge, so nothing in it can name its pane.
    const floor = await bareFloor(entry, base);
    // Whether it starts its CLI in YOLO is the plan's own word.
    const bareYolo = floor.yolo;
    logLaunchYolo(paneId, entry.id, "bare", base.yolo === true, bareYolo);
    return {
      plan: {
        command: entry.detect.bin,
        args: floor.args,
        env: mcpEnv,
        ...(bareYolo && { yolo: true }),
        // The pane runs, and the deck cannot hear or reach it: said so on
        // the plan, which the pane's status and the bell read.
        unconnected: { cause: "plan-failed", error },
      },
      deliver,
    };
  }
  // The hook's command must be covered by its plugin's exec capability —
  // warn for a trusted built-in (a bug to fix), CLAMP for an external
  // (falling back to the agent's own binary, which the registration gate
  // proved covered): a sandboxed plugin must not pick the program. The
  // clamped launch is the bare one, so it carries the same declared floor.
  let unconnected: UnconnectedLaunch | undefined;
  if (
    owner &&
    !execCovers(owner.manifest.capabilities, output.command ?? "$SHELL")
  ) {
    log.warn(
      "web:agents",
      `${entry.id}: plan command "${output.command}" is not exec-covered by ${pluginId}`,
    );
    if (owner.source === "external") {
      // Bare arguments cannot reopen a conversation. Reject before
      // installing a plan that would silently start a different one.
      if (variant.kind === "resume") throw new Error("resume-command-refused");
      // Nor can they carry a model.
      if (choice) throw new Error("model-command-refused");
      unconnected = { cause: "command-refused", pluginId, command: output.command ?? "$SHELL" };
      const floor = await bareFloor(entry, base);
      output.command = entry.detect.bin;
      delete output.roleCoverage;
      delete output.modelDelivery;
      output.args = floor.args;
      output.yolo = floor.yolo;
      output.env = [];
      output.envDefaults = [];
    }
  }
  const { token, bridge, failure } = armed;
  unconnected ??= failure;
  // The client is a normal authenticated terminal. Neither the host
  // bridge nor the client's MCP environment is inherited by the service.
  let service: SpawnPlan["service"];
  // No client: this CLI has no use for a service, and its terminal starts
  // on the plan it already has. A launch that needs one rejects instead.
  const client = await connect?.(launch, output);
  if (client && owner) {
    const grants = owner.manifest.capabilities;
    const command = client.command ?? output.command;
    if (!command || !execCovers(grants, command) || !execCovers(grants, client.service.command)) {
      throw new Error(`${pluginId}: shared launch requires exec grants for both commands`);
    }
    if (client.clientBridgeEnv) {
      const name = client.clientBridgeEnv;
      if (!/^[A-Z][A-Z0-9_]*$/.test(name) || !name.endsWith("_BRIDGE") || name === BRIDGE_ENV) {
        throw new Error(`${pluginId}: invalid client bridge variable`);
      }
      bridge.push([name, bridge[0][1]]);
    }
    service = {
      ...client.service,
      plugin: pluginId,
    };
    output.command = command;
    output.args = client.args ?? output.args;
    output.env = client.env ?? output.env;
    output.envDefaults = client.envDefaults ?? output.envDefaults;
  }
  const roleCoverage = client ? client.roleCoverage : output.roleCoverage;
  const modelDelivery = client ? client.modelDelivery : output.modelDelivery;
  const env = paneEnv(entry.id, mcpEnv, output.env, bridge);
  // Only a fork's surgery leaves scaffolding: a spawn or resume that declared
  // some is ignored. The removal is the lifecycle's, made as the plugin, held
  // natively to its own write roots.
  if (output.discard && variant.kind !== "fork") {
    log.warn("web:agents", `${entry.id}: ignoring a discard declared outside a fork plan`);
  }
  const discard: DeclaredDiscard | undefined =
    variant.kind === "fork"
      ? { plugin: pluginId, onceStarted: output.discard?.onceStarted ?? [], ifNeverStarted: output.discard?.ifNeverStarted ?? [] }
      : undefined;
  // Whether it starts its CLI in YOLO is the plan's own word.
  const yolo = output.yolo === true;
  logLaunchYolo(paneId, entry.id, variant.kind, base.yolo === true, yolo);
  return {
    plan: {
      command: output.command,
      ...(facts.roleId !== undefined && facts.role ? { roleId: facts.roleId } : {}),
      ...(facts.role && roleCoverage ? { roleCoverage } : {}),
      ...(modelDelivery && { modelDelivery }),
      ...(service && { service }),
      ...(owner?.source === "builtin" && service?.channelEnv && service.clientConfig === undefined && {
        panel: client?.clientBridgeEnv ? "worker" as const : "terminal" as const,
      }),
      ...(library.length > 0 && { library }),
      args: output.args,
      env,
      ...(output.envDefaults?.length ? { envDefaults: output.envDefaults } : {}),
      ...(yolo && { yolo: true }),
      ...(token ? { token } : {}),
      ...(variant.kind === "resume"
        ? {
            resumeOf: variant.sessionId,
            resumeOrigin: variant.origin,
            postbackMark: postbackCount(paneId),
            ...(variant.retry ? { resumeRetry: true } : {}),
          }
        : variant.kind === "fork"
          ? { forkOf: variant.sessionId }
          : {}),
      ...(unconnected ? { unconnected } : {}),
    },
    deliver,
    ...(discard && { discard }),
  };
}

export function findAgent(
  plugins: SpawnPluginAccess,
  agentType: string,
): { entry: AgentContribution; pluginId: string } | undefined {
  return plugins.agents().find((c) => c.entry.id === agentType);
}
