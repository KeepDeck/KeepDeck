import { MCP_SIGNED_OUT } from "../../domain/mcp";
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
  /** Its CLI can be told of one library server only: all of them are the
   * deck's to run and come to it as one. */
  joined: boolean;
  /** Its agent runs on another machine, on the servers as they are. */
  remote: boolean;
}

/**
 * Which of a pane's servers go through the deck, which its CLI reaches
 * itself, and which it does not get. Decided here and nowhere else.
 *
 * Through the deck go KeepDeck's own server, a library server that shares its
 * connection and, for a managed CLI or one that takes them joined, every
 * library server. The deck answers only a caller that names its pane, so a
 * pane without a bridge gets none of them: it would show a failed server
 * instead of none. Nor does a CLI that takes them joined while the deck's
 * socket is down: it starts without them. The rest keep the CLI's full native
 * MCP transport.
 */
export function routeMcp(entries: McpAccess["entries"], { bridge, managed, joined, remote }: McpRoute) {
  const throughDeck = ({ spec, oauth }: McpAccess["entries"][number]) =>
    oauth !== undefined || isDeckServer(spec) || managed || joined || spec.shareConnection === true;
  const deck = entries.map(({ spec }) => spec).find(isDeckServer);
  const served = bridge && (deck !== undefined || !joined || remote);
  const given = entries.filter((item) =>
    item.oauth !== undefined ? item.oauth !== MCP_SIGNED_OUT && !remote && bridge && deck !== undefined : served || !throughDeck(item),
  );
  const withheld = entries.filter((item) => !given.includes(item)).map(({ spec }) => spec.name);
  const library: NonNullable<SpawnPlan["library"]> = [];
  if (remote) return { injected: given, library, withheld };
  /** A library server as its CLI is told of it: the deck's own command. */
  const reference = (through: McpStdioServerSpec, name: string, ...which: string[]) => ({
    spec: {
      name, transport: "stdio", libraryToolServer: true,
      command: through.command, args: [...through.args, ...which],
      ...(through.envPassthrough && { envPassthrough: through.envPassthrough }),
    } satisfies McpStdioServerSpec,
    env: [],
  });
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
      library.push({ ...identity, transport: "http", url: spec.url, headers: spec.headers ?? {}, bearerToken,
        ...(item.oauth && { oauth: item.oauth }) });
    }
    return reference(deck, spec.name, "--library", spec.name);
  });
  if (joined && deck && library.length > 0) {
    return {
      injected: [...given.filter(({ spec }) => isDeckServer(spec)), reference(deck, "library", "--library-joined")],
      library,
      withheld,
    };
  }
  return { injected, library, withheld };
}
