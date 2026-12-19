import type { AgentHooks, PluginSettings, SettingsField } from "@keepdeck/plugin-api";
import { plainText, runOpencode, type ExecPorts } from "./exec";
import { localServerConfig } from "./launch";
import { tabsDefault } from "./tabs";
import { opencodeVersion, type Client } from "./version";

const SHARED_SERVER = "sharedServer";
const VERSION_TIMEOUT_MS = 3_000;

export function sharedServerField(client: Client): SettingsField {
  const requirement = client === "opencode-native"
    ? "OpenCode Native requires OpenCode 2 (opencode) on PATH."
    : "Requires OpenCode 2.";
  return {
    kind: "boolean",
    key: SHARED_SERVER,
    label: "Share a local server (experimental)",
    description: "Only new local panes in the same directory within one team can share a server. " +
      "Shared panes have no KeepDeck tools, mail, session tracking or automatic resume. " +
      "YOLO panes always start separately. " + requirement,
    default: false,
  };
}

// Native reports its own release. The service runs the separate opencode
// binary, so check that binary only after the user opts in.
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
): NonNullable<AgentHooks["service.plan"]> {
  return async ({ cliVersion }) => {
    const values = await ctx.settings.read();
    if (values[SHARED_SERVER] !== true) return null;
    const clientVersion = opencodeVersion(cliVersion);
    if (!clientVersion) return null;
    const native = client === "opencode-native";
    const version = native ? await nativeServerVersion(ctx) : clientVersion;
    if (!version?.startsWith("2.")) return null;
    return {
      service: {
        key: native ? `${client}-${clientVersion}-${version}` : `opencode-${version}`,
        command: "opencode",
        args: ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
        env: [["OPENCODE_CONFIG_CONTENT", JSON.stringify(localServerConfig())]],
        // OpenCode 2's server-process.ts and database-path.ts select the
        // profile by path. Inline config can carry pane tools and credentials.
        inheritEnv: ["OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG", "OPENCODE_DB", "OPENCODE_DISABLE_CHANNEL_DB"],
        ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
        clientFlag: "--server",
      },
      envDefaults: [tabsDefault(values)],
    };
  };
}
