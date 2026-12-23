import {
  isDeckServer,
  isJsonRecord,
  mapMcpServers,
  shellQuote,
  type CwdArm,
  type McpServerSpec,
  type PluginEnv,
  type PluginFs,
  type SpawnMcpInput,
} from "@keepdeck/plugin-api";
import { MCP_DESCRIPTOR } from "./companion";
import { kimiPluginsDirectory } from "./home";

/**
 * kimi's MCP delivery. kimi takes servers on neither argv nor env, and has two
 * doors for them:
 *
 * - A PLUGIN's servers. KeepDeck's own server comes through the companion
 *   `keepdeck` (resources/keepdeck), which loads beside whatever the project
 *   declares. It is installed once per kimi home, so the pane's server is
 *   named in the pane's environment ([`kimiMcpEnv`]).
 * - `<cwd>/.kimi-code/mcp.json`. The library's servers differ by workspace, so
 *   they stay in this file: this plugin renders it and declares it for the
 *   pane's cwd (`arm.plan`); the host plants it — beside its marker, never
 *   over a config of the user's, kept out of git, taken back with the
 *   worktree. The manifest says the delivery is the cwd (`integration.mcp` →
 *   `delivery: "cwd"`), which is how the host knows a folder shared by two
 *   panes cannot carry a per-pane secret.
 *
 * Until the companion is installed, KeepDeck's server is in the file too. The
 * environment names it on every launch, so a wrong guess about the companion
 * can offer the tools twice but never leaves a pane without them.
 */

/** What the companion's launcher runs (resources/keepdeck/mcp.sh): the command
 * line of the pane's KeepDeck server, quoted for a shell. */
export const KIMI_MCP_ENV = "KEEPDECK_KIMI_MCP";

/** The pane's environment for the companion — nothing when KeepDeck's server
 * is not among the pane's. */
export function kimiMcpEnv(mcp: SpawnMcpInput | undefined): [string, string][] {
  const deck = mcp?.servers.find(isDeckServer);
  return deck ? [[KIMI_MCP_ENV, [deck.command, ...deck.args].map(shellQuote).join(" ")]] : [];
}

/** Whether kimi starts the companion in a session opened now: its registry
 * has it, enabled. Read anew for each launch — the user can remove or disable
 * it in kimi at any time. A registry that cannot be read says no. */
export async function deckServedByPlugin(services: {
  fs: Pick<PluginFs, "readFile">;
  env: PluginEnv;
}): Promise<boolean> {
  try {
    const { text } = await services.fs.readFile(`${await kimiPluginsDirectory(services.env)}/installed.json`);
    const registry: unknown = JSON.parse(text ?? "");
    const plugins = isJsonRecord(registry) && Array.isArray(registry.plugins) ? registry.plugins : [];
    return plugins.some(
      (plugin: unknown) => isJsonRecord(plugin) && plugin.id === MCP_DESCRIPTOR.id && plugin.enabled === true,
    );
  } catch {
    return false;
  }
}

/** Where kimi reads its MCP config, relative to the pane's cwd. */
export const KIMI_MCP_PATH = ".kimi-code/mcp.json";

/** The pane's MCP file, or nothing — no servers means no file, and a file an
 * earlier launch planted is taken back. KeepDeck's own server is left out of
 * it when the companion serves it. */
export function kimiMcpArms(mcp: SpawnMcpInput | undefined, deckByPlugin: boolean): CwdArm[] {
  const servers = (mcp?.servers ?? []).filter((server) => !(deckByPlugin && isDeckServer(server)));
  return servers.length > 0 ? [{ kind: "file", path: KIMI_MCP_PATH, content: kimiMcpConfig(servers) }] : [];
}

/** The `mcp.json` body for one pane, in kimi's own shape (`mcpServers`, keyed
 * by name — the format claude's config also uses, which is why kimi calls the
 * repo-root variant "Claude-compatible").
 *
 * A remote server names its `transport` outright — kimi's loader discriminates
 * on that field — and carries the bearer token as `bearerTokenEnvVar`, kimi's
 * own token-from-env field, so the value stays in the pane's environment. A
 * stdio server's `envPassthrough` renders nothing: kimi hands its MCP children
 * its whole environment.
 *
 * ASSUMED LOADER: kimi-code 0.31.1, where every claim above was probed. The
 * field names are kimi's, not a standard's, and a loader that renames one
 * does not fail — it silently drops the server, or reads the token from
 * nowhere. Re-probe against a new kimi before trusting a changed shape. */
export function kimiMcpConfig(servers: readonly McpServerSpec[]): string {
  const mcpServers = Object.fromEntries(
    mapMcpServers<[string, Record<string, unknown>]>(servers, {
      stdio: (server) => [server.name, { command: server.command, args: server.args }],
      http: (server) => [
        server.name,
        {
          transport: "http",
          url: server.url,
          ...(server.headers ? { headers: server.headers } : {}),
          ...(server.bearerTokenEnv
            ? { bearerTokenEnvVar: server.bearerTokenEnv }
            : {}),
        },
      ],
    }),
  );
  return `${JSON.stringify({ mcpServers }, null, 2)}\n`;
}
