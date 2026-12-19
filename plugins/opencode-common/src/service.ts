import type { AgentHooks, PluginSettings, SettingsField } from "@keepdeck/plugin-api";
import { plainText, runOpencode, type ExecPorts } from "./exec";
import { DECK_SOCKET_ENV } from "../resources/keepdeck-plugin/deck-socket.js";
import { OPENCODE_SESSION_ENV } from "./opening";
import { opencodeVersion, type Client } from "./version";

const SHARED_SERVER = "sharedServer";
const VERSION_TIMEOUT_MS = 3_000;

export function sharedServerField(client: Client): SettingsField {
  const requirement = client === "opencode-native"
    ? "Native needs opencode 2.6.4+ on PATH and approval of the KeepDeck TUI plugin in /plugins."
    : "Requires OpenCode 2.6.4 or later.";
  return {
    kind: "boolean",
    key: SHARED_SERVER,
    label: "Share a local server",
    description: "Compatible local panes can share a server across project directories. " +
      "Each terminal checks direct KeepDeck calls against its active conversation. " +
      "YOLO panes and panes with extra injected MCP servers start separately. " + requirement,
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

export function servicePlan(
  ctx: ExecPorts & { settings: Pick<PluginSettings, "read"> },
  client: Client,
): NonNullable<AgentHooks["service.connect"]> {
  return async ({ cliVersion, target, yolo, mcp, skills, cwd }, direct) => {
    if (target || yolo || direct.args[0] !== "--standalone") return null;
    // A library server can depend on values scoped to this terminal.
    // Forwarding it without those values would silently drop its tools.
    if (mcp?.servers.some((server) => server.transport !== "stdio" || !server.deckSocket)) return null;
    const config = direct.env.find(([name]) => name === "OPENCODE_CONFIG_CONTENT");
    const deck = direct.env.find(([name]) => name === DECK_SOCKET_ENV);
    if (!config || !deck) return null;
    const values = await ctx.settings.read();
    if (values[SHARED_SERVER] === false) return null;
    const clientVersion = opencodeVersion(cliVersion);
    if (!clientVersion) return null;
    const native = client === "opencode-native";
    const resumed = direct.env.find(([name]) => name === OPENCODE_SESSION_ENV);
    const version = native ? await nativeServerVersion(ctx) : clientVersion;
    if (!version?.startsWith("2.")) return null;
    const [, minor, patch] = version.split(".").map(Number);
    if (minor < 6 || (minor === 6 && patch < 4)) return null;
    // The same server loads its inline config for every location. Deliver
    // the staged directory through the terminal for this location only.
    const common: Record<string, unknown> = JSON.parse(config[1]);
    delete common.skills;
    const env: [string, string][] = [...direct.env];
    if (skills) env.push(["OPENCODE_KEEPDECK_SKILLS", JSON.stringify({ cwd, dir: skills.dir })]);
    if (native) {
      env.push(["OPENCODE_KEEPDECK_DECK", deck[1]]);
      if (resumed) env.push(["OPENCODE_KEEPDECK_SESSION", resumed[1]]);
    }
    return {
      service: {
        key: native ? `${client}-${clientVersion}-${version}` : `opencode-${version}`,
        command: "opencode",
        args: ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
        env: [[config[0], JSON.stringify(common)]],
        channelEnv: "OPENCODE_KEEPDECK_CHANNEL",
        // OpenCode 2's server-process.ts and database-path.ts select the
        // profile by path. Inline config can carry pane tools and credentials.
        inheritEnv: ["OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG", "OPENCODE_DB", "OPENCODE_DISABLE_CHANNEL_DB"],
        ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
        clientFlag: "--server",
      },
      // Native passes only OPENCODE_* variables to the TUI plugin worker.
      ...(native && { clientBridgeEnv: "OPENCODE_KEEPDECK_BRIDGE" }),
      ...((native || skills) && { env }),
      args: direct.args.slice(1),
    };
  };
}
