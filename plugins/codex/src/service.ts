import type {
  AgentHooks,
  PluginExec,
  PluginSettings,
  SettingsField,
} from "@keepdeck/plugin-api";
import manifest from "../manifest.json";

export const SHARED_SERVER = {
  kind: "boolean",
  key: "sharedServer",
  label: "Share a local server (experimental)",
  description: "Use one local Codex 0.179.0 server across projects and teams. " +
    "Requires the native Codex executable and KeepDeck tools. Incompatible launches use the normal client.",
  default: true,
} satisfies SettingsField;

type Ports = {
  settings: Pick<PluginSettings, "read">;
  services: { exec: PluginExec };
};

// Only a release verified with this TUI's experimental dynamic tools protocol.
// The server gets no part of the terminal's environment or normal arguments.
function servicePlan(version: string, clientArgIndex: number) {
  return {
    key: `codex-${version}`,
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
    clientFlag: "--remote",
    clientArgIndex,
  };
}

export function connectCodex(ctx: Ports): NonNullable<AgentHooks["service.connect"]> {
  return async (input, direct, tools) => {
    if (input.cliVersion !== "0.179.0" || input.target || input.yolo || direct.yolo || direct.command !== "codex") {
      return null;
    }
    // A user-library server may have its own credentials or a pane-specific
    // environment. Keep the whole prepared plan in that case.
    const servers = input.mcp?.servers;
    const deck = servers?.[0];
    if (servers?.length !== 1 || deck?.name !== "keepdeck" || deck.transport !== "stdio" ||
        !deck.deckSocket?.client || !deck.deckSocket.path.startsWith("/")) return null;
    if ((await ctx.settings.read())[SHARED_SERVER.key] === false) return null;
    const action = direct.args[direct.args.length - 2];
    const tail = action === "resume" || action === "fork" ? direct.args.slice(-2) : [];
    try {
      // The bundled endpoint names the signed host binary. Its worker
      // dispatcher runs before GUI startup and selects this plugin by ID.
      const command = deck.command;
      if (!command.startsWith("/")) return null;
      const args = ["--plugin-worker", manifest.id];
      // Only public catalog data goes to the compatibility check. Credentials
      // belong to the eventual terminal. Reject legacy snapshots before
      // attaching a service so the original resume or fork remains intact.
      if (tail.length && !tools?.length) return null;
      const probe = tail.length ? [...tail, JSON.stringify(tools)] : [];
      const check = await ctx.services.exec.runOnce({
        key: JSON.stringify([command, ...args, ...probe]),
        command,
        args: [...args, "--check", ...probe],
      });
      if (!check.ok) return null;
      return {
        service: servicePlan(input.cliVersion, args.length),
        command,
        args: [...args, "--cd", input.cwd, ...tail],
        env: [...direct.env, ["KEEPDECK_CODEX_PANE", JSON.stringify({
          deck: deck.deckSocket,
        })]],
      };
    } catch {
      return null;
    }
  };
}
