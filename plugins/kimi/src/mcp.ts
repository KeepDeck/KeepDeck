import { isDeckServer, isJsonRecord, shellQuote, type McpStdioServerSpec, type SpawnMcpInput } from "@keepdeck/plugin-api";
import type { KimiConfig } from "./config";

/**
 * kimi's MCP delivery. kimi takes servers on neither argv nor env, only from
 * files, of which the project's is the user's own, and from its plugins. So
 * they all come through the companion `keepdeck` (resources/keepdeck), which
 * loads beside whatever the project declares.
 *
 * The companion is installed once per kimi home and its list of servers is
 * fixed, while the library's differ by workspace. So it has two: KeepDeck's
 * own, and the library's as ONE, which the deck joins (this plugin's manifest
 * asks for it: `integration.mcp` with `library: "joined"`). Two rather than
 * one, so a library that is slow to answer never holds up KeepDeck's tools.
 * What each runs in this pane is named in the pane's environment.
 */

/** What the companion's launcher runs (resources/keepdeck/mcp.sh) for
 * KeepDeck's own server: its command line, quoted for a shell. */
export const KIMI_MCP_ENV = "KEEPDECK_KIMI_MCP";
/** The same for the library. */
export const KIMI_LIBRARY_ENV = "KEEPDECK_KIMI_LIBRARY";

/** How long kimi may hold a session's first request for its MCP servers. Its
 * own 2 s ends before the deck has answered for a slow library (5 s at most,
 * `JOINED_LIST` in crates/mcp), and a session offers no tool that came later.
 * An upper bound: kimi goes on as soon as every server has answered. */
const LIBRARY_WAIT_MS = 6000;

/** The wait a pane with a library starts with, as env defaults. None when the
 * user's own `config.toml` sets one: kimi lays its env over that file, so a
 * default here would take their number away. */
export function kimiMcpWait(config: KimiConfig | undefined): [string, string][] {
  const mcp = config?.mcp;
  if (isJsonRecord(mcp) && mcp.startup_wait_ms !== undefined) return [];
  return [["KIMI_MCP_STARTUP_WAIT_MS", String(LIBRARY_WAIT_MS)]];
}

/** The pane's environment for the companion — nothing for a server that is
 * not among the pane's. */
export function kimiMcpEnv(mcp: SpawnMcpInput | undefined): [string, string][] {
  const servers = mcp?.servers ?? [];
  const deck = servers.find(isDeckServer);
  const library = servers.find(
    (server): server is McpStdioServerSpec => server.transport === "stdio" && server.libraryToolServer === true,
  );
  const line = ({ command, args }: McpStdioServerSpec) => [command, ...args].map(shellQuote).join(" ");
  return [
    ...(deck ? [[KIMI_MCP_ENV, line(deck)] satisfies [string, string]] : []),
    ...(library ? [[KIMI_LIBRARY_ENV, line(library)] satisfies [string, string]] : []),
  ];
}
