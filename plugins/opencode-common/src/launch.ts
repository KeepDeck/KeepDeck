/**
 * How a pane's opencode is launched — one interface, a whole launch per
 * generation, each composed from parts.
 *
 * It used to be one function deciding everything in turn — the plugin, the
 * servers, the permission mode, the skills dialect, the config dir, the
 * warm-up, the flags — with the version and the remote target tested in
 * several places on the way. Each new carrier added another test of the
 * same two facts. Here a part knows nothing of versions: it is simply in a
 * generation's launch or not, and [`launchFor`] is the one place that reads
 * the version and the target.
 *
 * The draft holds only what EVERY launch carries. Whatever one generation
 * needs (a config dir, a flag) is a part of that generation's launch, never a
 * field of the draft.
 */
import {
  errorMessage,
  isDeckServer,
  isJsonRecord,
  releasedSince,
  yoloFloor,
  yoloSwitch,
  type PluginResources,
  type SpawnPlanInput,
  type SpawnPlanOutput,
} from "@keepdeck/plugin-api";
import { cliConfig, type CliSettings } from "./cliConfig";
import { DECK_SOCKET_ENV, encodeDeckSocket, ROLE_ENV } from "../resources/keepdeck-plugin/deck-socket.js";
import type { SkillsConfigDirs } from "./layout";
import { screenPlugin, type ScreenPluginPorts } from "./screenPlugin";
import { isLibraryReference, mcpConfigFragment } from "./mcp";
import { generationOf, type Client } from "./version";
import { warmConfigDir, type WarmPorts } from "./warm";

/** What a launch needs: the plugin's own resources, what warming a config
 * dir takes, and the builder of the skills config dirs (one per plugin, so
 * its builds are ordered across launches). */
export interface LaunchPorts extends WarmPorts {
  services: WarmPorts["services"] & ScreenPluginPorts["services"];
  client?: Client;
  resources: PluginResources;
  configDirs: SkillsConfigDirs;
  tabs: CliSettings;
}

/** What a launch is decided from. */
export type LaunchInput = Pick<
  SpawnPlanInput,
  "mcp" | "skills" | "target" | "yolo" | "cliVersion" | "workspace" | "role"
>;

/** What every launch of opencode carries, while it is being assembled. */
export interface LaunchDraft {
  /** Becomes ONE `OPENCODE_CONFIG_CONTENT`: opencode reads it once, so a
   * second assignment would silently drop the first. */
  config: Record<string, unknown>;
  env: [string, string][];
  envDefaults: [string, string][];
  args: string[];
  /** The launch carries opencode's YOLO switch ([`yoloSwitch`]). */
  yolo?: boolean;
  /** The launch installs the role in the system prompt, and for how long. */
  roleCoverage?: SpawnPlanOutput["roleCoverage"];
}

/** One way to prepare a launch: a whole generation's, or one part of it. */
export interface OpencodeLaunch {
  prepare(input: LaunchInput, draft: LaunchDraft): Promise<void>;
}

/** Parts in order — itself a launch. */
export const composed = (...parts: OpencodeLaunch[]): OpencodeLaunch => ({
  async prepare(input, draft) {
    for (const part of parts) await part.prepare(input, draft);
  },
});

/** A part that needs nothing awaited. */
const part = (prepare: (input: LaunchInput, draft: LaunchDraft) => void): OpencodeLaunch => ({
  async prepare(input, draft) {
    prepare(input, draft);
  },
});

/**
 * KeepDeck's own opencode plugin, by absolute path under the legacy `plugin`
 * key — the one shape both generations load (task-425): 1.x finds its
 * `index.js`, 2.x migrates the key and refuses a FILE path. The array form is
 * additive (plugin origins concatenate), so nothing in the user's own config
 * is replaced. Its reporter and courier stay separate components inside it
 * (resources/keepdeck-plugin/index.js says why they are one entry).
 */
const keepdeckServerPlugin = (ctx: LaunchPorts): OpencodeLaunch => ({
  async prepare(_input, draft) {
    const dir = await pluginDir(ctx);
    if (dir) draft.config.plugin = [dir];
  },
});

/** The plugin's directory, or null when this bundle does not ship it.
 * `resources.path` answers about files, so the directory is found through its
 * entry — which also keeps a bundle missing the entry from injecting a
 * directory opencode cannot load. */
async function pluginDir(ctx: Pick<LaunchPorts, "resources">): Promise<string | null> {
  const entry = await ctx.resources.path("keepdeck-plugin/index.js");
  return entry ? entry.slice(0, -"/index.js".length) : null;
}

/** The MCP servers, in the same config variable as the plugin. */
const mcpServers = part((input, draft) => {
  Object.assign(draft.config, mcpConfigFragment(input.mcp) ?? {});
});

/**
 * The local TUI handles KeepDeck and prepared library references. Never
 * write the library shims into a location's shared OpenCode config.
 *
 * On 2.x opencode starts its MCP servers as children of `opencode serve`,
 * which runs in a session of its own, outside the pane's terminal. The deck
 * places a socket caller by that terminal, so a shim there is nobody's pane.
 * The plugin's deck tools (resources/keepdeck-plugin/deck-tools.js) call the
 * socket from the managed service’s TUI client. Only that terminal receives
 * the socket and its secret.
 *
 * One part decides the plugin and both halves of the handoff, so a pane never
 * offers KeepDeck's tools twice, and never loses them to one half missing: a
 * bundle without the plugin keeps every server opencode's, as on 1.x.
 */
const keepdeckV2 = (ctx: LaunchPorts): OpencodeLaunch => ({
  async prepare(input, draft) {
    const servers = (input.mcp?.servers ?? []).filter((server) => !isLibraryReference(server));
    const dir = await pluginDir(ctx);
    if (!dir) {
      Object.assign(draft.config, mcpConfigFragment({ servers }) ?? {});
      return;
    }
    draft.config.plugin = [dir];
    Object.assign(draft.config, mcpConfigFragment({ servers: servers.filter((server) => !isDeckServer(server)) }) ?? {});
    const deck = servers.find(isDeckServer);
    if (deck) draft.env.push([DECK_SOCKET_ENV, encodeDeckSocket(deck.deckSocket)]);
  },
});

/**
 * The pane's approval mode, said where the reporter can hear it.
 *
 * With approvals skipped, opencode answers its own prompts within
 * milliseconds — measured, 715 of 732 pairs inside one second — and its reply
 * carries the same "once" a person's would. So nothing on the wire tells an
 * automatic approval from a human one, and the deck announced "needs
 * approval" for prompts nobody was ever going to see.
 *
 * The deck STATES the mode rather than the reporter discovering it, because
 * discovery was measured impossible: the TUI runs plugins in a worker whose
 * argv is the worker's own, the effective config is identical leaf for leaf
 * in both modes, and the worker's environment carries nothing about it.
 *
 * Per pane, not per agent: the mode is a choice made at each spawn. On a
 * REMOTE pane it reaches nobody — a client of a remote server does not load
 * the plugins its own config names.
 *
 * The flag itself is not here: it belongs to each launch's arguments, in the
 * place that launch has always put it. The mode said is the one the plan
 * starts in, so this part comes after the arguments: a pane asked for YOLO
 * whose launch cannot carry the switch (a 1.x remote pane) is not told its
 * approvals are skipped.
 */
const permissionMode = part((_input, draft) => {
  if (draft.yolo) draft.env.push(["KEEPDECK_OPENCODE_SKIPS_APPROVALS", "1"]);
});

/**
 * The role, for KeepDeck's plugin to add to every request of the pane's
 * conversations (resources/keepdeck-plugin/role-prompt.js). On 2.x the
 * variable is the terminal's alone, which hands the role to the shared server.
 *
 * Without the plugin the plan claims nothing, and the host delivers the role
 * into the conversation.
 */
const roleInSystem = part((input, draft) => {
  if (!input.role || !draft.config.plugin) return;
  draft.env.push([ROLE_ENV, input.role]);
  draft.roleCoverage = "process";
});

/** On 1.x only where opencode names the conversation to the hook: from 1.1.20
 * on (packages/plugin at that tag). Before that a subagent could not be told
 * from the main agent. */
const roleV1: OpencodeLaunch = {
  async prepare(input, draft) {
    if (releasedSince(input.cliVersion, [1, 1, 20]) === true) await roleInSystem.prepare(input, draft);
  },
};

/** opencode's YOLO switch: auto-allows every ask prompt while explicit deny
 * rules in the user's own config stay enforced. */
const YOLO_SWITCH = ["--dangerously-skip-permissions"];

/** The floor of a launch whose plan threw: still in YOLO, when it was
 * asked — the switch both lines take. */
const yoloFlags = (client?: Client) => client === "opencode-native" ? ["--auto"] : YOLO_SWITCH;
export const bareFloor = (client: Client) => yoloFloor(yoloFlags(client));

/**
 * 1.x: the shared skills as an EXTRA config directory — opencode loads
 * `OPENCODE_CONFIG_DIR` on top of the global and project ones (additive,
 * probe-verified on 1.18.3). This plugin builds it in its own workspace
 * directory (layout.ts), STABLE across launches: opencode treats its config
 * dir as a writable home (plugin node_modules, account/state files —
 * field-verified), so only the skills it holds are rebuilt.
 *
 * An env DEFAULT, not an override: `OPENCODE_CONFIG_DIR` is a variable the
 * user may legitimately own (their custom config home), and a user-set value
 * must win over skills delivery.
 *
 * Then bootstrapped, so the dependency install does not happen inside the
 * pane's own boot (see warm.ts). A directory that could not be built costs
 * the pane its skills, not its launch.
 */
const skillsConfigDir = (ctx: LaunchPorts): OpencodeLaunch => ({
  async prepare(input, draft) {
    if (!input.skills) return;
    let dir: string;
    try {
      dir = await ctx.configDirs.build(input.workspace, input.skills);
    } catch (e) {
      ctx.log.warn(`skills config dir not built; launching without skills: ${errorMessage(e)}`);
      return;
    }
    draft.envDefaults.push(["OPENCODE_CONFIG_DIR", dir]);
    await warmConfigDir(ctx, dir);
  },
});

/**
 * 1.x: KeepDeck's TUI plugin (resources/keepdeck-plugin/route-observer.js),
 * which tells the server half which session the user is looking at — `/new`
 * and `/sessions` move only the TUI, and mail followed a session nobody could
 * see (task-435).
 *
 * NOT named `tui.*`: opencode 2.x resolves a plugin directory's TUI entry by
 * the bare name `tui`, found a `tui.json` there, and refused it — "1 plugin
 * failed" on every 2.x pane (task-448, measured).
 *
 * Through a file that ships beside it, `tui-v1.json` = `{"plugin":
 * ["./route-observer.js"]}`: a relative spec resolves against the file
 * (config/plugin.ts:42-54 at v1.19.3; verified live), so nothing is written at
 * launch. opencode reads `OPENCODE_TUI_CONFIG` ON TOP of the user's own TUI
 * config, and the file holds nothing but `plugin`, so their theme and keys
 * stay theirs (verified live).
 *
 * Kept apart from the skills' config dir on purpose (user decision): each
 * rides its own variable, so a user who owns one of them loses only that one.
 * An env DEFAULT, for the same reason as the config dir: a user-set value
 * wins, and the pane then simply has no observer — mail behaves as it did
 * before there was one.
 */
const tuiObserver = (ctx: LaunchPorts): OpencodeLaunch => ({
  async prepare(_input, draft) {
    const config = await ctx.resources.path("keepdeck-plugin/tui-v1.json");
    if (config) draft.envDefaults.push(["OPENCODE_TUI_CONFIG", config]);
  },
});

/**
 * 2.x: extra skill paths in the config — the bare `<skill>/SKILL.md` layout it
 * scans (config/plugin/skill-scan.ts), listed under its own `/skills`.
 *
 * Never `OPENCODE_CONFIG_DIR` here: on 2.x it REPLACES the user's global
 * config instead of adding to it (util/src/global.ts at v2.1.2; verified
 * live, task-425), so a pane would lose the user's providers, plugins and
 * instructions.
 */
const skillsInConfig = part((input, draft) => {
  if (input.skills) draft.config.skills = [input.skills.dir];
});

/** 1.x arguments. */
const invocationV1 = part((input, draft) => {
  draft.args.push(...yoloSwitch(input, draft, YOLO_SWITCH));
});

/** An idle sweep unloads the location's plugins, including the mail.wake
 * watcher. Keep the location in memory for the life of the local 2.x server. */
export function localServerConfig(config: Record<string, unknown> = {}) {
  const experimental = isJsonRecord(config.experimental) ? config.experimental : {};
  return { ...config, experimental: { ...experimental, location_idle_timeout: false } };
}

/** The config the shared 2.x server runs on, as a local pane's launch leaves
 * it once what is the pane's own is out; null when this bundle does not ship
 * the plugin. */
export async function sharedServerConfig(ctx: Pick<LaunchPorts, "resources">): Promise<Record<string, unknown> | null> {
  const dir = await pluginDir(ctx);
  return dir ? localServerConfig({ plugin: [dir] }) : null;
}

// The host inserts --server when the shared process has passed its readiness probe.
const invocationV2 = (client?: Client) => part((input, draft) => {
  draft.config = localServerConfig(draft.config);
  draft.args.push(...yoloSwitch(input, draft, yoloFlags(client)));
});

/**
 * A remote pane: THIS process is a local thin client of the opencode server
 * on the box, where the agent runs. The client REPLACES the normal
 * invocation, so the launch is settled here — no `-s`, no fork surgery:
 * session continuity is the server's job.
 *
 * It gets nothing local: no config dir, no skills, no warm-up — a thin
 * client loads none of them, so they would only be a directory warmed for
 * nothing. Its plugin and servers are the server's, from the server's own
 * environment.
 *
 * 1.x: the `attach <url>` subcommand, and never with the YOLO switch. 1.x
 * knows `--dangerously-skip-permissions` only on the TUI and `run`, and
 * parses strictly: `attach` handed it prints its help and exits
 * (packages/opencode/src/cli/cmd/attach.ts:7-61, index.ts:104-116 at
 * v1.19.6). So a 1.x remote pane asked for YOLO starts without it and says
 * so — its asks are the server's config to settle — rather than not
 * starting at all.
 */
const remoteAttach = (endpoint: string) =>
  part((_input, draft) => {
    draft.args.push("attach", endpoint);
  });

/**
 * 2.x has no `attach`: the root reads it as a directory and exits. Its
 * client is the root itself with `--server <url>`
 * (packages/cli/src/commands/commands.ts:22-28 at v2.5.1), never beside
 * `--standalone`, which it refuses (services/server-connection.ts:32-33).
 * The YOLO switch works there: the TUI answers the server's asks itself
 * (commands/handlers/default.ts:133).
 */
const remoteServer = (endpoint: string, client?: Client) =>
  part((input, draft) => {
    draft.args.push("--server", endpoint, ...yoloSwitch(input, draft, yoloFlags(client)));
  });

/** Which launch this pane gets, and whether it settles the invocation whole
 * — THE place the target is read; the generation is version.ts's answer.
 * How a recorded session opens on top of the launch is opening.ts's.
 *
 * Local launches are validated by the plugin before this stage. */
export function launchFor(
  ctx: LaunchPorts,
  input: LaunchInput,
): { launch: OpencodeLaunch; settles: boolean } {
  const shared = [keepdeckServerPlugin(ctx), mcpServers];
  const v2 = generationOf(input.cliVersion, ctx.client) === 2;
  if (input.target?.kind === "nativeServer") {
    const remote = v2
      ? composed(cliConfig(ctx.tabs), remoteServer(input.target.endpoint, ctx.client))
      : remoteAttach(input.target.endpoint);
    return { launch: composed(...shared, remote, permissionMode), settles: true };
  }
  if (v2) {
    const settings = ctx.client === "opencode-native" ? [ctx.tabs, screenPlugin(ctx, () => pluginDir(ctx))] : [ctx.tabs];
    return {
      launch: composed(cliConfig(...settings), keepdeckV2(ctx), skillsInConfig, invocationV2(ctx.client), permissionMode, roleInSystem),
      settles: false,
    };
  }
  return {
    launch: composed(...shared, skillsConfigDir(ctx), tuiObserver(ctx), invocationV1, permissionMode, roleV1),
    settles: false,
  };
}

/** The draft onto the hook's output: the config as ONE variable, ahead of the
 * rest of the environment. */
export function render(draft: LaunchDraft, output: SpawnPlanOutput): void {
  if (Object.keys(draft.config).length > 0) {
    output.env.push(["OPENCODE_CONFIG_CONTENT", JSON.stringify(draft.config)]);
  }
  output.env.push(...draft.env);
  (output.envDefaults ??= []).push(...draft.envDefaults);
  output.args.push(...draft.args);
  if (draft.yolo) output.yolo = true;
  if (draft.roleCoverage) output.roleCoverage = draft.roleCoverage;
}

/** Everything a launch of this CLI carries before a session is named; true
 * when the launch is settled whole (a remote pane). */
export async function stageLaunch(
  ctx: LaunchPorts,
  input: LaunchInput,
  output: SpawnPlanOutput,
): Promise<boolean> {
  const { launch, settles } = launchFor(ctx, input);
  const draft: LaunchDraft = { config: {}, env: [], envDefaults: [], args: [] };
  await launch.prepare(input, draft);
  render(draft, output);
  return settles;
}
