/**
 * The harness the plan suites share: the states a build reads (installed
 * plugins, staged skills, MCP access), the fixtures a claude-shaped agent
 * needs, and a per-suite host that registers agents and builds panes the
 * way the orchestrator's reconcile does.
 *
 * Every plan suite imports THIS and drives its own `describe` through the
 * harness, so the two suites (the plan itself, and MCP through the plan)
 * cannot drift in how a pane is built.
 */
import { act } from "react";
import { MIN_COMPATIBLE_API_VERSION } from "@keepdeck/plugin-api";
import type {
  AgentContribution,
  Disposable,
  SpawnSkillsInput,
  WorkspaceRef,
} from "@keepdeck/plugin-api";
import { EMPTY_SPAWN_CONTEXT, type SpawnPlan } from "./plans";
import { paneExecutionCwd, type Team, type Workspace } from "../../domain/deck";
import { seatOnRoot, type SeatedPane } from "../../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { InstalledPlugin } from "../../plugins/model/installed";
import {
  createContributionRegistries,
  type ContributionRegistries,
} from "../../plugins/registries/contributions";
import { buildStartPlan, paneSpawnFacts, peekPaneSpawnSpec, type SpawnPluginAccess } from ".";
import type { CwdArmAsk, McpAccess, PaneSpawnFacts } from "./plan";
import type { SpawnPlanContext } from "./plans";
// Straight from the module: the barrel deliberately does not carry it.
import { resetPaneSpawnSpecs } from "./cache";

/**
 * The plugin side of launching a pane, for tests: the narrow port itself,
 * answered from state a test sets — which agents are registered, which
 * plugins are installed, what each CLI says its version is.
 */
export interface SpawnPluginsFake {
  plugins: SpawnPluginAccess;
  registries: ContributionRegistries;
  state: { installed: InstalledPlugin[]; versions: Map<string, string> };
}

export function createSpawnPluginsFake(): SpawnPluginsFake {
  const registries = createContributionRegistries();
  const state = { installed: [] as InstalledPlugin[], versions: new Map<string, string>() };
  return {
    registries,
    state,
    plugins: {
      agents: () => registries.agents.list(),
      installed: (pluginId) =>
        state.installed.find((plugin) => plugin.manifest.id === pluginId),
      cliVersion: async (agentId) => state.versions.get(agentId) ?? null,
    },
  };
}

/** An agent contribution with its required fields filled plainly — the
 * fields a test cares about given. */
export function agentContribution(
  over: Partial<AgentContribution> & { id: string },
): AgentContribution {
  return { label: over.id, detect: { bin: over.id }, hooks: {}, ...over };
}

/** A fake answering for these agents, registered by one plugin. */
export function spawnPluginsWith(
  agents: AgentContribution[],
  pluginId = "p",
): SpawnPluginsFake {
  const fake = createSpawnPluginsFake();
  for (const agent of agents) fake.registries.agents.add(pluginId, agent);
  return fake;
}

/** An installed, active plugin with a complete manifest — the fields a test
 * cares about given, the rest the plainest valid values. */
export function installedPlugin(over: {
  id?: string;
  source?: InstalledPlugin["source"];
  capabilities?: InstalledPlugin["manifest"]["capabilities"];
}): InstalledPlugin {
  return {
    manifest: {
      id: over.id ?? "test-plugin",
      name: "Test plugin",
      version: "0.0.0",
      minApiVersion: MIN_COMPATIBLE_API_VERSION,
      category: "cli",
      capabilities: over.capabilities ?? [],
      contributes: {},
    },
    source: over.source ?? "builtin",
    required: false,
    status: { kind: "active" },
  };
}

const fake = createSpawnPluginsFake();
export const hostState = fake.state;
export const plugins = fake.plugins;

// Staged skills are a host fact the plan build ASKS for — the worktree manager
// resolves them (and owns which directories get armed), so here it is a thunk
// and tests pick what it answers.
export const skillsState = { views: null as SpawnSkillsInput | null };
export const stagedSkills = () => Promise.resolve(skillsState.views);

// MCP access is asked for the same way: the servers every agent's plugin is
// handed, to render its own way.
export const mcpState = {
  entries: [] as McpAccess["entries"],
};
/** A local server with nothing to carry, and a remote one carrying its token. */
export const local = (
  name: string,
  command: string,
  args: string[] = [],
): McpAccess["entries"][number] => ({
  spec: { name, transport: "stdio", command, args },
  env: [],
});
export const GH_TOKEN: [string, string] = ["GH_TOKEN", "ghp_secret"];
export const github: McpAccess["entries"][number] = {
  spec: { name: "github", transport: "http", url: "https://mcp.example/", bearerTokenEnv: "GH_TOKEN" },
  env: [GH_TOKEN],
};
export const specsOf = (entries: McpAccess["entries"]) => entries.map(({ spec }) => spec);
export const mcpAccess = (_target: { paneId?: string; cwd: string }) =>
  Promise.resolve({ entries: mcpState.entries } satisfies McpAccess);

/** What reached the cwd-arming port: the agent and its request, in order. */
export const armState = { calls: [] as Parameters<CwdArmAsk>[] };
export const armCwd: CwdArmAsk = async (agentId, request) => {
  armState.calls.push([agentId, request]);
};

/** A live bridge: the run root, plus the per-pane inbox the host creates
 * before each spawn. The pane's OWN directory is what reaches the agent. */
export const ctx = {
  ...EMPTY_SPAWN_CONTEXT,
  bridgeDir: "/bridge/run-1",
  bridgeSocket: "/bridge/a1b2c",
  paneBridgeDir: (paneId: string) => Promise.resolve(`/bridge/run-1/${paneId}`),
};
export const W1: WorkspaceRef = { id: "ws-1", instance: "workspace-instance-1" };

/** A claude-shaped agent: reporter args on spawn, --resume on resume. */
export const adopting: AgentContribution = {
  id: "claude",
  label: "Claude Code",
  detect: { bin: "claude" },
  hooks: {
    "spawn.plan": (_input, output) => {
      output.args = ["--settings", "{hook}"];
    },
    "resume.plan": (input, output) => {
      output.args = ["--resume", input.sessionId];
    },
  },
};

/** One workspace on /repo holding `teams`; a pane that names no seat sits
 * on its root team (`seatOnRoot`). */
export const ws = (panes: SeatedPane[], teams?: Team[]): Workspace[] => [
  seatOnRoot({
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "ws",
    folders: [{ id: "root", path: "/repo" }],
    worktreeBaseDir: null,
    ...(teams && { teams }),
    panes,
  }),
];

/** Let the build→cache→tick chain settle. */
export const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => {});
};

/** Build each pane's plan fresh, as the lifecycle machine asks for a
 * pane's start — under a command of its own, which stands — wherever the
 * pane's folder is known. */
export async function buildFreshPlans(
  access: SpawnPluginAccess,
  workspaces: Workspace[],
  context: SpawnPlanContext,
  asks: Pick<PaneSpawnFacts, "stagedSkills" | "mcpAccess" | "armCwd">,
): Promise<void> {
  let op = 0;
  for (const workspace of workspaces) {
    for (const pane of workspace.panes) {
      const cwd = paneExecutionCwd(workspace, pane);
      if (cwd === null) continue;
      op += 1;
      await buildStartPlan(access, pane.agentType, paneSpawnFacts(workspace, pane, cwd, asks), context, null, null, { op, index: 0 }, () => true);
    }
  }
}

/** One suite's host: registers agents for its tests, builds panes, and
 * collects what landed in the cache. `reset` before each test, `teardown`
 * after. */
export function planHarness() {
  let registered: Disposable[] = [];
  const harness = {
    /** What landed in the cache at the last `mount`, by pane id. */
    seen: {} as Record<string, SpawnPlan>,
    register(agent: AgentContribution) {
      registered.push(fake.registries.agents.add("test-plugin", agent));
    },
    /** Drop every agent this suite registered — a test that swaps the
     * agent mid-way calls it before registering the next. */
    disposeAgents() {
      for (const d of registered) d.dispose();
      registered = [];
    },
    /** Build every pane's plan fresh, as the machine asks for a start,
     * and collect what landed in the cache. */
    async mount(workspaces: Workspace[], context: typeof ctx = ctx) {
      await buildFreshPlans(plugins, workspaces, context, { stagedSkills, mcpAccess, armCwd });
      harness.seen = {};
      for (const workspace of workspaces) {
        for (const pane of workspace.panes) {
          const spec = peekPaneSpawnSpec(pane.id);
          if (spec) harness.seen[pane.id] = spec;
        }
      }
    },
    reset() {
      resetPaneSpawnSpecs();
      hostState.installed = [];
      hostState.versions.clear();
      skillsState.views = null;
      mcpState.entries = [];
      armState.calls = [];
      harness.seen = {};
    },
    teardown() {
      harness.disposeAgents();
    },
  };
  return harness;
}
