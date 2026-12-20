import type {
  AgentHooks,
  PluginExec,
  PluginSettings,
  SettingsField,
  SpawnPlanInput,
} from "@keepdeck/plugin-api";
import manifest from "../manifest.json";

// This is the release verified with the TUI's experimental dynamic tools protocol.
const VERSION = "0.179.0";

export const SHARED_SERVER = {
  kind: "boolean",
  key: "sharedServer",
  label: "Share a local server",
  description: `Local panes require the native Codex ${VERSION} executable, one shared server and KeepDeck tools. ` +
    "Turning this off prevents local Codex launches.",
  default: true,
} satisfies SettingsField;

type Ports = {
  settings: Pick<PluginSettings, "read">;
  services: { exec: PluginExec };
};

// Used by PTYs and background reads. Only PTYs have a --remote argument,
// working directory, dynamic tool catalog and KeepDeck credentials.
export const CODEX_SERVICE = {
  key: `codex-${VERSION}`,
  command: "codex",
  args: ["app-server", "--listen"],
  env: [],
  inheritEnv: ["CODEX_HOME"],
  ready: {
    kind: "unixSocket" as const,
    prefix: "unix://",
    probe: {
      kind: "webSocket" as const,
      method: "initialize",
      params: JSON.stringify({ clientInfo: { name: "keepdeck", title: "KeepDeck", version: manifest.version } }),
      resultField: "userAgent",
      then: "initialized",
    },
  },
};

async function localEndpoint(ctx: Pick<Ports, "settings">, input: SpawnPlanInput) {
  if ((await ctx.settings.read())[SHARED_SERVER.key] === false) {
    throw new Error("Enable Share a local server in the Codex settings to start a local pane.");
  }
  if (input.cliVersion !== VERSION) {
    throw new Error(`Install native Codex ${VERSION} to use the shared server with KeepDeck tools.`);
  }
  const servers = input.mcp?.servers;
  if (servers && servers.length > 1) {
    throw new Error("Shared Codex cannot isolate additional MCP servers. Remove them from this pane before starting.");
  }
  const deck = servers?.[0];
  if (deck?.name !== "keepdeck" || deck.transport !== "stdio" ||
      !deck.deckSocket?.client || !deck.deckSocket.path.startsWith("/") || !deck.command.startsWith("/")) {
    throw new Error("Shared Codex needs a connected KeepDeck tool socket. Wait for KeepDeck to finish starting and retry.");
  }
  return { command: deck.command, socket: deck.deckSocket };
}

export function validateCodex(ctx: Pick<Ports, "settings">) {
  return async (input: SpawnPlanInput): Promise<void> => {
    if (!input.target) await localEndpoint(ctx, input);
  };
}

export function connectCodex(ctx: Ports): NonNullable<AgentHooks["service.connect"]> {
  return async (input, direct, tools) => {
    if (input.target) return null;
    const { command, socket } = await localEndpoint(ctx, input);
    if (direct.command !== "codex" || (direct.yolo === true) !== (input.yolo === true)) {
      throw new Error("This launch plan is incompatible with the shared Codex server.");
    }
    const action = direct.args[direct.args.length - 2];
    const tail = action === "resume" || action === "fork" ? direct.args.slice(-2) : [];
    // Codex 0.179 accepts permission overrides on thread/start and
    // thread/fork, but the remote TUI refuses them for thread/resume.
    if (input.yolo && action === "resume") {
      throw new Error("Codex cannot resume a remote thread with permission overrides. Turn off YOLO to resume it.");
    }
    // Only public catalog data goes to the compatibility check. Credentials
    // are available exclusively in the PTY after the host grants a lease.
    if (tail.length && !tools?.length) {
      throw new Error("Wait for the KeepDeck tool catalog to load before reopening this Codex conversation.");
    }
    const args = ["--plugin-worker", manifest.id];
    const probe = tail.length ? [...tail, JSON.stringify(tools)] : [];
    const check = await ctx.services.exec.runOnce({
      key: JSON.stringify([command, ...args, ...probe]),
      command,
      args: [...args, "--check", ...probe],
    });
    if (!check.ok) {
      throw new Error(tail.length
        ? "Cannot reopen this Codex conversation. Check the native executable and saved KeepDeck tool catalog."
        : "Cannot start the Codex terminal worker. Check that the native Codex executable is on PATH.");
    }
    return {
      service: { ...CODEX_SERVICE, clientFlag: "--remote", clientArgIndex: args.length },
      command,
      args: [...args, "--cd", input.cwd, ...tail],
      env: [...direct.env, ["KEEPDECK_CODEX_PANE", JSON.stringify({
        deck: socket,
        ...(input.yolo && { yolo: true }),
      })]],
    };
  };
}
