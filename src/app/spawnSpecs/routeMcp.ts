import type { McpStdioServerSpec } from "@keepdeck/plugin-api";
import type { McpAccess } from "./plan";
import type { SpawnPlan } from "./plans";

/** A managed server gets no library credentials. A local CLI using its own
 * MCP client can also opt into a pooled connection via the existing shim.
 * Direct, unshared entries keep the CLI's full native MCP transport. */
export function routeMcp(entries: McpAccess["entries"], managed: boolean, remote: boolean) {
  const library: NonNullable<SpawnPlan["library"]> = [];
  if (remote) return { injected: entries, library };
  const deck = entries.map(({ spec }) => spec).find(
    (spec): spec is McpStdioServerSpec => spec.transport === "stdio" && !!spec.deckSocket,
  );
  const injected = entries.map((item) => {
    const { spec, env, workspace } = item;
    if (spec === deck || (!managed && !spec.shareConnection)) return item;
    if (!deck?.deckSocket) {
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
    };
    return { spec: reference, env: [] };
  });
  return { injected, library };
}
