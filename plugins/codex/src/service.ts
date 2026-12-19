import type { AgentHooks, PluginSettings, SettingsField } from "@keepdeck/plugin-api";
import manifest from "../manifest.json";
import { releasedSince } from "./version";

export const SHARED_SERVER = {
  kind: "boolean",
  key: "sharedServer",
  label: "Share a local server (experimental)",
  description: "Only new local panes in the same directory within one team can share a server. " +
    "Shared panes have no KeepDeck tools, mail, session tracking or automatic resume. " +
    "YOLO panes always start separately. Requires Codex 0.156 or later.",
  default: false,
} satisfies SettingsField;

export function servicePlan(
  settings: Pick<PluginSettings, "read">,
): NonNullable<AgentHooks["service.plan"]> {
  return async ({ cliVersion, cwd }) => {
    if (!cliVersion || !/^\d+\.\d+(?:\.\d+)?$/.test(cliVersion)) return null;
    if (releasedSince(cliVersion, [0, 156, 0]) !== true) return null;
    if ((await settings.read())[SHARED_SERVER.key] !== true) return null;
    return {
      service: {
        key: `codex-${cliVersion}`,
        command: "codex",
        args: ["app-server", "--listen"],
        env: [],
        inheritEnv: ["CODEX_HOME"],
        ready: {
          kind: "unixSocket",
          prefix: "unix://",
          probe: {
            kind: "webSocket",
            method: "initialize",
            params: JSON.stringify({ clientInfo: { name: "keepdeck", title: "KeepDeck", version: manifest.version } }),
            resultField: "userAgent",
            then: "initialized",
          },
        },
        clientFlag: "--remote",
      },
      args: ["--cd", cwd],
    };
  };
}
