/**
 * What a pane's PTY spawn needs beyond the pane itself, and the per-install
 * constants it is built against.
 *
 * Application shapes, deliberately here and not in the domain. A plan is
 * argv, environment and two process credentials; the context is the bridge's
 * address and directory; the protocol version mirrors a constant in the Rust
 * bridge.
 * Every one of those changes when a MECHANISM changes — a CLI's flags, the
 * bridge's envelope — never when a product rule does, and no domain module
 * consumes any of them. (They were in `domain/agents` because they are plain
 * data with no imports; purity is not what makes something domain.)
 *
 * `ResumeOrigin` stays behind in the domain, and belongs there: WHO asked for
 * a resume decides whether a session that refuses may silently become a
 * different conversation, which is a product rule that survives replacing the
 * UI with a CLI.
 */
import type { ModelChoice, ModelDelivery, SpawnPlanOutput } from "@keepdeck/plugin-api";
import type { AgentType, ResumeOrigin, UnconnectedLaunch } from "../../domain/agents";
import type { SharedService } from "../../ipc/generated/pty/SharedService";
import type { SpawnOptions } from "../../ipc/session";

/** Bridge protocol version this app speaks — a plain change counter over the
 * env schema AND the envelope schema.
 *
 * One number, three languages, and nothing but a comment held them together
 * until `scripts/reporterScripts.test.mjs` started pinning them. It said
 * "mirrors wire.rs" while wire.rs had moved on: the deck refused every
 * version but 2, this armed panes with 1, and it went unnoticed because
 * nothing reads the field — reporters carry the version in the envelope
 * themselves. A var that lies about its own protocol is a var the first
 * reporter to check it would refuse.
 *
 * 3: the bridge answers on a unix socket, named by `socket` where `url`
 * stood. */
export const BRIDGE_PROTOCOL_VERSION = 3;

/** Per-install constants, resolved once at boot (`session_spawn_context`). */
export interface SpawnPlanContext {
  /** This run's bridge directory — the root the panes' own live under;
   * "" = bridge unavailable, identity mechanisms off. */
  bridgeDir: string;
  /** Where this run's bridge door answers — its unix socket — and the only
   * lane a reporter has. "" = unavailable, and a pane is then armed with
   * nothing at all: a reporter with no address has nowhere to report, and
   * arming one anyway would leave it looking alive for its whole life. */
  bridgeSocket: string;
  /** Create (or reuse) the directory belonging to ONE pane and answer its
   * path. It carries the deck's doorbell — the one thing still travelling as
   * a file, because it runs deck-to-pane and the surface cannot push. Asked
   * per spawn, because it has to exist before the agent that watches it. */
  paneBridgeDir(paneId: string): Promise<string>;
  /** The model and the effort a conversation last ran on. Never rejects:
   * undefined when nobody knows. */
  lastModel(agent: AgentType, sessionId: string): Promise<ModelChoice | undefined>;
}

/** A context with the bridge off — safe boot fallback. */
export const EMPTY_SPAWN_CONTEXT: SpawnPlanContext = {
  bridgeDir: "",
  bridgeSocket: "",
  paneBridgeDir: () => Promise.reject(new Error("the bridge is unavailable")),
  lastModel: async () => undefined,
};

/** What a pane's PTY spawn needs beyond the pane itself. */
export interface SpawnPlan {
  /** A continuation prepared before admission has to land in this role. */
  roleId?: string | null;
  /** Coverage reported by the plan that will actually run. */
  roleCoverage?: SpawnPlanOutput["roleCoverage"];
  /** The plan's word of the model it carries, asked for or not: the core
   * compares it with what the start command asked. */
  modelDelivery?: ModelDelivery;
  library?: SpawnOptions["library"];
  service?: SharedService;
  /** Only a built-in client with a per-location channel can serve private calls. */
  panel?: "terminal" | "worker";
  /** Program to run — the hook's word (prefilled with the detected binary;
   * `null` = the user's shell). Absent only on degraded bare plans. */
  command?: string | null;
  args: string[];
  env: [string, string][];
  /** Env pairs applied only when the key is NOT already inherited — a
   * user-owned variable beats a plugin's default (see SpawnPlanOutput). */
  envDefaults?: [string, string][];
  /** The plan starts the agent in YOLO, as its plugin says
   * (`SpawnPlanOutput.yolo`) — what the pane runs in until the agent reports
   * its own mode. Absent = not in YOLO. */
  yolo?: boolean;
  /** The pane's secret, PER PANE and NOT per build: a reporter names it in
   * its envelope, an MCP client in its greeting. Both read it from the
   * bridge variable, and both doors count it only from the pane's own
   * terminal, while its session is live: reaching a door is not enough to
   * speak for a pane, and a lingering child of a dead pane is refused.
   *
   * INVARIANT: rebuilding a plan for a pane whose process is still alive
   * must REUSE the cached token (`buildPlan` does; any new plan-building
   * path must too) — the session was registered with the secret its process
   * was spawned with, and the tail lane keeps following under it. Only an
   * explicit restart, which drops the spec first, mints fresh. */
  token?: string;
  /** Host bookkeeping: the recorded session this plan tries to RESUME. Set
   * only on resume plans — the resume-failure detector keys off it. */
  resumeOf?: string;
  /** Host bookkeeping: this plan IS the one quiet retry a refused resume
   * earned — the machine's. */
  resumeRetry?: boolean;
  /** Host bookkeeping: the source session cloned by a FORK plan. */
  forkOf?: string;
  /** The first accepted local session binding emitted by that fork — the
   * mark that the fork has started, so what only its start needed is
   * settled once and a later `/new` in the same process is not taken for
   * it. */
  forkSessionId?: string;
  /** The origin determines whether a quiet exit requires a registry check. */
  resumeOrigin?: ResumeOrigin;
  /** Host bookkeeping: the pane's accepted-postback count when this plan
   * was built. An exit with the count still here means the resume never
   * became a session — the machine reads it off the launch's exit report. */
  postbackMark?: number;
  /** Why the deck cannot hear this plan's agent — set on a launch that fell
   * back to the bare floor (the plugin's plan threw, or an external plan
   * named a program it may not run), and on one given no bridge to report
   * through, whose setup it otherwise has. Absent = connected. */
  unconnected?: UnconnectedLaunch;
}

/** The variable a pane's reporters and MCP clients read the deck's address
 * and the pane's secret from — the bridge, as a plan arms it. */
export const BRIDGE_ENV = "KEEPDECK_BRIDGE";

/** Whether a plan's process can report to the deck at all: its environment
 * carries the bridge. A bare launch (task-572) does not, and neither does a
 * plan whose pane directory could not be made — a token alone is no lane.
 * Beside the shape it reads. */
export function planReports(plan: SpawnPlan | undefined): boolean {
  return plan?.env.some(([key]) => key === BRIDGE_ENV) ?? false;
}
