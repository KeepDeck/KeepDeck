import { CommandRefusal } from "../../presentation/commandFailure";
import type { ArgSpec, CommandArgs, CommandRegistry, CommandSource } from "../../domain/commands";
import {
  MCP_SPEC_SHAPE,
  NEW_MCP_SERVER_SHARES_CONNECTION,
  mcpServerSummary,
  parseMcpServerSpec,
} from "../../domain/mcp";
import type { McpLibrary } from "../mcpLibrary";
import type { CommandDeck } from ".";
import { requiredStr, text } from "./args";
import { SCOPE, libraryScopeOf, libraryWriterOf } from "./scope";

/**
 * The MCP-server library as commands — the CRUD half of the deck's control
 * surface for MCP servers, the twin of `./skills`. Registered in the core set,
 * not inside a transport, because the registry is the single door every
 * invoker comes through: MCP projects these into tools, and voice, hotkeys
 * and a future palette get them for free.
 *
 * A server's definition is ONE JSON document — the same document the library
 * keeps on disk — passed as the `spec` argument. The two transports carry
 * different fields and the registry's arguments are flat primitives, so the
 * codec that reads the file reads the argument too, with the same strictness
 * and the same words; a caller learns one format.
 *
 * Nothing that leaves through these commands carries a credential: a listing
 * or a read names a server's variables and says whether a token is set. An
 * agent that needs to change one sends a whole spec.
 */

export interface McpCommandDeps {
  deck(): CommandDeck;
  library: McpLibrary;
}

const NAME: ArgSpec = {
  name: "name",
  type: "string",
  required: true,
  description:
    "The server's name — the key every agent files it under, and the prefix of its tools (letters, digits, hyphens, underscores)",
};

const SPEC: ArgSpec = {
  name: "spec",
  type: "string",
  required: true,
  // The shape is the codec's own statement of itself, so a key added or
  // dropped there changes this sentence with it.
  description: `The server as JSON — ${MCP_SPEC_SHAPE}. "args" is a list of strings, "env" and "headers" are objects of strings. Values under env and bearerToken are stored privately and reach the server through its environment, never through a config file. "shareConnection" is a boolean: true lets panes that use this server with the same settings (and, for stdio, the same working directory) share one connection through KeepDeck instead of each starting its own; false gives every pane its own. Left out, it is ${NEW_MCP_SERVER_SHARES_CONNECTION} for a new server and unchanged on update. Nothing else is accepted.`,
};

/** The body a `spec` argument holds, read by the file's own codec — or the
 * codec's refusal, worded for the caller. `sharing` stands in for a spec
 * that does not say whether to share. */
function bodyOf(args: CommandArgs, sharing: boolean) {
  const verdict = parseMcpServerSpec(text(args, SPEC.name), sharing);
  if (verdict.kind === "malformed") throw new CommandRefusal(`spec: ${verdict.reason}`);
  return verdict.body;
}

export function registerMcpCommands(
  registry: CommandRegistry,
  deps: McpCommandDeps,
): (() => void)[] {
  const library = deps.library;
  const scope = (args: CommandArgs, source: CommandSource) =>
    libraryScopeOf(args, source, deps.deck);
  const writer = (source: CommandSource) => libraryWriterOf(source, deps.deck);

  return [
    registry.register({
      id: "mcp.list",
      title: "List MCP servers",
      args: [SCOPE],
      run: async (args, source) =>
        (await library.list(scope(args, source))).map((row) =>
          row.verdict.kind === "ok"
            ? { name: row.name, ...mcpServerSummary(row.verdict.body), ...(row.login && { login: row.login }) }
            : // A file the codec cannot read is still listed, with its reason:
              // hidden, the caller could neither fix nor delete it.
              { name: row.name, malformed: row.verdict.reason },
        ),
    }),

    registry.register({
      id: "mcp.read",
      title: "Read an MCP server",
      args: [SCOPE, NAME],
      run: async (args, source) => {
        const draft = await library.read(scope(args, source), requiredStr(args, NAME.name));
        return { name: draft.name, ...mcpServerSummary(draft.body), ...(draft.login && { login: draft.login }) };
      },
    }),

    registry.register({
      id: "mcp.create",
      title: "Create an MCP server",
      args: [SCOPE, NAME, SPEC],
      run: async (args, source) => {
        const name = requiredStr(args, NAME.name);
        const body = bodyOf(args, NEW_MCP_SERVER_SHARES_CONNECTION);
        await library.create(scope(args, source), { name, body }, writer(source));
        return { name };
      },
    }),

    registry.register({
      id: "mcp.update",
      title: "Update an MCP server",
      args: [SCOPE, NAME, SPEC],
      run: async (args, source) => {
        const name = requiredStr(args, NAME.name);
        const where = scope(args, source);
        // A file that cannot be read is being repaired: it has no setting to keep.
        const current = await library.read(where, name).catch(() => null);
        const sharing = current ? current.body.shareConnection === true : NEW_MCP_SERVER_SHARES_CONNECTION;
        await library.update(where, { name, body: bodyOf(args, sharing) }, writer(source));
        return { name };
      },
    }),

    registry.register({
      id: "mcp.rename",
      title: "Rename an MCP server",
      args: [
        SCOPE,
        { name: "from", type: "string", required: true, description: "The server's current name" },
        { name: "to", type: "string", required: true, description: "Its new name" },
      ],
      run: async (args, source) => {
        const to = requiredStr(args, "to");
        await library.rename(scope(args, source), requiredStr(args, "from"), to, writer(source));
        return { name: to };
      },
    }),

    registry.register({
      id: "mcp.delete",
      title: "Delete an MCP server",
      args: [SCOPE, NAME],
      run: async (args, source) => {
        const name = requiredStr(args, NAME.name);
        await library.remove(scope(args, source), name, writer(source));
        return { name };
      },
    }),
  ];
}
