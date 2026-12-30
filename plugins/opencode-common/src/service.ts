import {
  isJsonRecord,
  type AgentHooks,
  type ModelCatalogInput,
  type PluginResources,
  type PluginSettings,
  type SettingsField,
  type SharedClientPlan,
  type SpawnPlanInput,
} from "@keepdeck/plugin-api";
import { plainText, runOpencode, type ExecPorts } from "./exec";
import { DECK_SOCKET_ENV, LIBRARY_ENV } from "../resources/keepdeck-plugin/deck-socket.js";
import { sharedServerConfig } from "./launch";
import { isLibraryReference } from "./mcp";
import { OPENCODE_SESSION_ENV } from "./opening";
import { isV1, opencodeVersion, type Client } from "./version";

const SHARED_SERVER = "sharedServer";
const VERSION_TIMEOUT_MS = 3_000;

export function sharedServerField(client: Client): SettingsField {
  const requirement = client === "opencode-native"
    ? "Native needs opencode 2.6.4+ on PATH. If prompted, approve KeepDeck in /plugins."
    : "Requires OpenCode 2.6.4 or later in the 2.x series. 1.x panes start without it.";
  return {
    kind: "boolean",
    key: SHARED_SERVER,
    label: "Share a local server",
    description: "All local panes use one server per plugin. Turning this off prevents local launches. " + requirement,
    default: true,
  };
}

// Native reports its own release. The service runs the separate opencode
// binary, so check that binary only when sharing is enabled.
async function nativeServerVersion(ctx: ExecPorts): Promise<string | undefined> {
  try {
    const server = { services: ctx.services, client: "opencode" as const };
    const run = await runOpencode(server, ["--version"], undefined, VERSION_TIMEOUT_MS);
    return run.code === 0 ? opencodeVersion(plainText(run.text)) : undefined;
  } catch {
    return undefined;
  }
}

type ServicePorts = ExecPorts & { settings: Pick<PluginSettings, "read"> };
type Service = SharedClientPlan["service"];

const NO_PLUGIN = "Cannot load the KeepDeck OpenCode plugin. Check the plugin installation.";

async function validateClient(ctx: ServicePorts, client: Client, cliVersion: string | undefined) {
  if ((await ctx.settings.read())[SHARED_SERVER] === false) {
    throw new Error("Enable Share a local server in the OpenCode plugin settings to start a local pane.");
  }
  const version = opencodeVersion(cliVersion);
  if (!version) throw new Error("Cannot determine the OpenCode client version. Check the CLI on PATH.");
  if (client === "opencode") requireServerVersion(version);
}

/** Recheck the terminal selection even when a fork already pinned its service. */
function clientLibrary(input: SpawnPlanInput): string[] {
  const servers = input.mcp?.servers ?? [];
  const names = servers.filter(isLibraryReference).map((server) => server.name);
  const direct = servers.filter((server) => !isLibraryReference(server));
  if (direct.length > 1 || new Set(names).size !== names.length) {
    throw new Error("Shared OpenCode cannot isolate additional MCP servers. Remove them from this pane before starting.");
  }
  const deck = direct[0];
  if (deck?.name !== "keepdeck" || deck.transport !== "stdio" ||
      deck.libraryToolServer || !deck.deckSocket?.client || !deck.deckSocket.path.startsWith("/")) {
    throw new Error("A connected KeepDeck tool socket is required. Wait for KeepDeck to finish starting and retry.");
  }
  return names;
}

export function validateOpenCode(ctx: ServicePorts, client: Client) {
  return async (input: SpawnPlanInput) => {
    if (input.target || isV1(input.cliVersion, client)) return;
    await validateClient(ctx, client, input.cliVersion);
    clientLibrary(input);
  };
}

function requireServerVersion(version?: string): asserts version is string {
  const [major, minor, patch] = (version ?? "").split(".").map(Number);
  if (!version || major !== 2 || minor < 6 || (minor === 6 && patch < 4)) {
    throw new Error("Install OpenCode 2.6.4 or later in the 2.x series on PATH to use the shared server.");
  }
}

/** The one recipe of the plugin's server, whoever asks for it: the host keeps
 * one server per plugin and refuses a second recipe. */
async function serverRecipe(
  ctx: ExecPorts,
  client: Client,
  cliVersion: string | undefined,
  config: Record<string, unknown>,
): Promise<Service> {
  const native = client === "opencode-native";
  const clientVersion = opencodeVersion(cliVersion);
  const version = native ? await nativeServerVersion(ctx) : clientVersion;
  requireServerVersion(version);
  return {
    key: native ? `${client}-${clientVersion}-${version}` : `opencode-${version}`,
    command: "opencode",
    args: ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
    env: [["OPENCODE_CONFIG_CONTENT", JSON.stringify(config)]],
    channelEnv: "OPENCODE_KEEPDECK_CHANNEL",
    // OpenCode 2's server-process.ts and database-path.ts select the
    // profile by path. Inline config can carry pane tools and credentials.
    inheritEnv: ["OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG", "OPENCODE_DB", "OPENCODE_DISABLE_CHANNEL_DB"],
    ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
    clientFlag: "--server",
  };
}

export function servicePlan(ctx: ServicePorts & { resources: PluginResources }, client: Client) {
  // The terminal must get the exact recipe its session was prepared on, even
  // if settings or PATH change before the final terminal plan is requested.
  const prepared = new WeakMap<object, Service>();
  const connect: NonNullable<AgentHooks["service.connect"]> = async (input, direct) => {
    if (input.target || isV1(input.cliVersion, client)) return null;
    const { cliVersion, skills, cwd } = input;
    const previous = prepared.get(direct);
    if (!previous) await validateClient(ctx, client, cliVersion);
    const library = clientLibrary(input);
    const config = direct.env.find(([name]) => name === "OPENCODE_CONFIG_CONTENT");
    const deck = direct.env.find(([name]) => name === DECK_SOCKET_ENV);
    if (!config || !deck) throw new Error(NO_PLUGIN);
    if ((direct.yolo === true) !== (input.yolo === true)) {
      throw new Error("The OpenCode terminal did not prepare the requested permission mode.");
    }
    const native = client === "opencode-native";
    const resumed = direct.env.find(([name]) => name === OPENCODE_SESSION_ENV);
    // The same server loads its inline config for every location. Deliver
    // the staged directory through the terminal for this location only.
    const common: unknown = JSON.parse(config[1]);
    if (!isJsonRecord(common)) throw new Error("Cannot read the OpenCode config prepared for this pane. Check the plugin installation.");
    delete common.skills;
    if (common.mcp) throw new Error("The shared server cannot inherit MCP settings from a pane.");
    const env: [string, string][] = [...direct.env];
    if (library.length) env.push([LIBRARY_ENV, JSON.stringify(library)]);
    if (skills) env.push(["OPENCODE_KEEPDECK_SKILLS", JSON.stringify({ cwd, dir: skills.dir })]);
    if (native) {
      env.push(["OPENCODE_KEEPDECK_DECK", deck[1]]);
      if (direct.yolo) env.push(["OPENCODE_KEEPDECK_SKIPS_APPROVALS", "1"]);
      if (resumed) env.push(["OPENCODE_KEEPDECK_SESSION", resumed[1]]);
    }
    return {
      service: previous ?? (await serverRecipe(ctx, client, cliVersion, common)),
      // Native passes only OPENCODE_* variables to the TUI plugin worker.
      ...(native && { clientBridgeEnv: "OPENCODE_KEEPDECK_BRIDGE" }),
      ...((native || skills || library.length > 0) && { env }),
      ...(direct.roleCoverage && { roleCoverage: direct.roleCoverage }),
      ...(direct.modelDelivery && { modelDelivery: direct.modelDelivery }),
      args: [...direct.args],
    };
  };
  return {
    connect,
    /** The terminal's server ahead of the terminal, for what makes its session
     * first. The host keeps it from each command to the next by `handoff`. */
    async prepare(input: SpawnPlanInput, output: Parameters<typeof connect>[1], handoff: string = crypto.randomUUID()) {
      const plan = await connect(input, output);
      if (!plan) throw new Error("A session is prepared only on a local OpenCode server.");
      const service = { ...plan.service, handoff };
      prepared.set(output, service);
      return service;
    },
    /** The same server for one read of the models, no terminal behind it. The
     * handoff keeps it between that read's commands: a server just started
     * lists no model at first, and without one each command starts its own. */
    async forModels({ cliVersion }: Pick<ModelCatalogInput, "cliVersion">): Promise<Service> {
      await validateClient(ctx, client, cliVersion);
      const config = await sharedServerConfig(ctx);
      if (!config) throw new Error(NO_PLUGIN);
      return { ...(await serverRecipe(ctx, client, cliVersion, config)), handoff: crypto.randomUUID() };
    },
  };
}
