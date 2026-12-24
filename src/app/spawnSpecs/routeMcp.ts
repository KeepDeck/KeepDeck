import { isDeckServer, type McpStdioServerSpec } from "@keepdeck/plugin-api";
import type { McpAccess } from "./plan";
import type { SpawnPlan } from "./plans";

/** What decides how a pane reaches its servers. */
export interface McpRoute {
  /** The pane has its bridge, so the deck can tell whose a call is. */
  bridge: boolean;
  /** Its CLI works through a managed service, which gets no library
   * credentials: every library server is the deck's to run. */
  managed: boolean;
  /** Its agent runs on another machine, on the servers as they are. */
  remote: boolean;
}

/**
 * Which of a pane's servers go through the deck, which its CLI reaches
 * itself, and which it does not get. Decided here and nowhere else.
 *
 * Through the deck go KeepDeck's own server, a library server that shares its
 * connection and, for a managed CLI, every library server. The deck answers
 * only a caller that names its pane, so a pane without a bridge gets none of
 * them: it would show a failed server instead of none. The rest keep the
 * CLI's full native MCP transport.
 */
export function routeMcp(entries: McpAccess["entries"], { bridge, managed, remote }: McpRoute) {
  const throughDeck = ({ spec }: McpAccess["entries"][number]) =>
    isDeckServer(spec) || managed || spec.shareConnection === true;
  const given = entries.filter((item) => bridge || !throughDeck(item));
  const withheld = entries.filter((item) => !given.includes(item)).map(({ spec }) => spec.name);
  const library: NonNullable<SpawnPlan["library"]> = [];
  if (remote) return { injected: given, library, withheld };
  const deck = given.map(({ spec }) => spec).find(isDeckServer);
  const injected = given.map((item) => {
    const { spec, env, workspace } = item;
    if (isDeckServer(spec) || !throughDeck(item)) return item;
    if (!deck) {
      throw new Error("A connected KeepDeck socket is required for managed MCP tools.");
    }
    const identity = { name: spec.name, workspace, shareConnection: spec.shareConnection };
    if (spec.transport === "stdio") {
      library.push({ ...identity, transport: "stdio", command: spec.command, args: spec.args, env: Object.fromEntries(env) });
    } else {
      const bearerToken = env.find(([key]) => key === spec.bearerTokenEnv)?.[1];
      if (spec.bearerTokenEnv && !bearerToken) throw new Error("Missing MCP server credential.");
      library.push({ ...identity, transport: "http", url: spec.url, headers: spec.headers ?? {}, bearerToken });
    }
    const reference: McpStdioServerSpec = {
      name: spec.name, transport: "stdio", libraryToolServer: true,
      command: deck.command, args: [...deck.args, "--library", spec.name],
      ...(deck.envPassthrough && { envPassthrough: deck.envPassthrough }),
    };
    return { spec: reference, env: [] };
  });
  return { injected, library, withheld };
}
