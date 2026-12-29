import { CommandRefusal } from "../presentation/commandFailure";
import type { McpAccountState } from "../ipc/generated/mcp/McpAccountState";
/**
 * The MCP-server library's owner: every read and every write, wherever it
 * comes from — the editor, an agent's command, the spawn path asking what a
 * workspace gets.
 *
 * The twin of `skillsLibrary.ts`, and the same shape for the same reason: a
 * library that existed only inside a React hook could not be reached by a
 * command, so the owner is a plain object the composition root builds once
 * and every door shares. It owns the RULES a write must pass (a valid name, a
 * body the codec can carry, a name no shipped server already holds) and the
 * NOTIFICATION that a write happened; the codec and the vocabulary are the
 * domain's, the bytes are the storage's.
 *
 * Nothing is staged: a server is data, and the spawn path reads the
 * effective set through [`McpLibrary.serversFor`] at plan time. A write
 * therefore reaches only NEW panes — the same standing limit skills have.
 */
import {
  MCP_SERVER_NAME_RULE,
  composeMcpServerFile,
  mcpServerBodyProblem,
  mcpServerNameProblem,
  parseMcpServerFile,
  sameMcpScope,
  type McpScope,
  type McpServerDraft,
  type McpServerRef,
  type McpServerVerdict,
} from "../domain/mcp";
import type { WriteSource } from "../domain/lifecycle";
import { log } from "../ipc/log";
import { createLibraryNotifier } from "./libraryNotifier";
import { injectableOf } from "./mcp/injectable";
import type { McpInjectable, McpServerSource } from "./mcp/injection";

/** One stored row, as the storage hands it up: a scope, a name, the file. */
export interface LibraryMcpServer {
  scope: McpScope;
  name: string;
  content: string;
  login?: McpAccountState;
}

/** The stored library itself. Injected so the owner can be driven without
 * IPC, and so the one adapter that knows the Rust command names stays below. */
/** The library's files. Every write names its writer — the agent writing,
 * as the app knows it, or null for the person at the UI — for the store's
 * gate to refuse one the lifecycle has forgotten. */
export interface McpStorage {
  fetch(): Promise<LibraryMcpServer[]>;
  /** A partial edit requires the original file to match under the write lock. */
  save(scope: McpScope, name: string, content: string, expectNew: boolean, writer: WriteSource | null, expected?: string): Promise<void>;
  rename(scope: McpScope, from: string, to: string, writer: WriteSource | null): Promise<void>;
  remove(scope: McpScope, name: string, writer: WriteSource | null): Promise<void>;
}

export interface McpLibraryPorts {
  storage: McpStorage;
  /** Names the bundled tier holds. A library entry under one would be
   * dropped by the injection's first-claim rule in every CLI, so authoring
   * one is refused here, where the refusal can be worded. */
  reserved: readonly string[];
}

/** One row as a surface lists it: the stored file already judged, so a
 * malformed one shows up with its reason instead of vanishing. */
export interface McpLibraryRow {
  scope: McpScope;
  name: string;
  verdict: McpServerVerdict;
  login?: McpAccountState;
}

/** Only successful changes of identity invalidate a server's ongoing actions. */
interface IdentityChange {
  removed?: McpServerRef;
  added?: McpServerRef;
}

export interface McpLibrary extends McpServerSource {
  /** The stored servers — one scope's, or every scope's when none is named.
   * THROWS on a backend failure: an empty library and one that could not be
   * read must never arrive as the same value. */
  list(scope?: McpScope): Promise<McpLibraryRow[]>;
  /** One server as the editable draft. REFUSES a name the scope does not
   * hold, and a file the codec cannot read — with the reason, so the user
   * can repair the file by hand. */
  read(scope: McpScope, name: string): Promise<McpServerDraft & Pick<McpLibraryRow, "login">>;
  /** Write a new server. Refused if the name is taken — by the STORAGE, the
   * one precondition this owner does not answer itself: the check has to
   * hold when the library could not be read at all. */
  create(scope: McpScope, draft: McpServerDraft, writer: WriteSource | null): Promise<void>;
  /** Overwrite an existing server — refused if there is none by that name,
   * so an update can never turn into a create. */
  update(scope: McpScope, draft: McpServerDraft | { name: string; shareConnection: boolean }, writer: WriteSource | null): Promise<void>;
  /** Rename by moving the file. Refused if `to` is taken, or reserved. */
  rename(scope: McpScope, from: string, to: string, writer: WriteSource | null): Promise<void>;
  /** Remove a server. Refused if there is none by that name: the storage
   * calls a missing file a success, which would answer "done" to a caller
   * that named the wrong server. */
  remove(scope: McpScope, name: string, writer: WriteSource | null): Promise<void>;
  /** Refresh on every write. Successful creates, removals and renames also
   * name the entries whose previous identity no longer applies. */
  subscribe(listener: (change?: IdentityChange) => void): () => void;
}

/** How a scope reads inside a refusal. Without the workspace id: no surface
 * shows one, and the caller already knows which workspace it asked about. */
const describeScope = (scope: McpScope): string =>
  scope.kind === "global" ? "the global library" : "this workspace's library";

export function createMcpLibrary(ports: McpLibraryPorts): McpLibrary {
  const notifier = createLibraryNotifier<[change?: IdentityChange]>();

  /** THE scope filter — asked by every read, answered once here. */
  async function rows(scope?: McpScope): Promise<LibraryMcpServer[]> {
    const all = await ports.storage.fetch();
    return scope ? all.filter((row) => sameMcpScope(row.scope, scope)) : all;
  }

  /** One scope's library, read ONCE, answering the two questions every
   * mutation asks of it — both refusals have their single home here. */
  async function library(scope: McpScope) {
    const all = await rows(scope);
    return {
      existing(name: string): LibraryMcpServer {
        const stored = all.find((row) => row.name === name);
        if (!stored) throw new CommandRefusal(`No server "${name}" in ${describeScope(scope)}`);
        return stored;
      },
      /** A COURTESY refusal, not the guard — the storage answers from the
       * disk, which is the check that survives a library we could not read. */
      requireFree(name: string): void {
        if (all.some((row) => row.name === name)) {
          throw new CommandRefusal(`"${name}" is already taken in ${describeScope(scope)}`);
        }
      },
    };
  }

  /** Every mutation goes through here, so "a write changed the library" is
   * said once — and said for a FAILED write too: once a call has reached the
   * storage the library may have changed whatever it answers. */
  async function writeThenNotify(write: () => Promise<void>, change?: IdentityChange): Promise<void> {
    try {
      await write();
    } catch (error) {
      notifier.notify();
      throw error;
    }
    notifier.notify(change);
  }

  /** One home for the two rules a NAME must pass to be authored: the grammar
   * every client accepts, and the bundled tier's reservation. A create and
   * a rename both ask; an update does not — the name identifies a file the
   * caller found on disk, and one a hand edit made must still be editable. */
  function requireAuthorable(name: string): void {
    const problem = mcpServerNameProblem(name);
    if (problem === "empty") throw new CommandRefusal("A server needs a name");
    if (problem === "invalid") {
      throw new CommandRefusal(`"${name}" is not a valid server name — ${MCP_SERVER_NAME_RULE}`);
    }
    if (ports.reserved.includes(name)) {
      throw new CommandRefusal(
        `"${name}" is a server KeepDeck ships with — every agent already has it; pick another name`,
      );
    }
  }

  /** The stored form of a draft someone authored here, refused before a
   * byte moves when the codec could not carry it. */
  function authoredFile(draft: McpServerDraft): string {
    switch (mcpServerBodyProblem(draft.body)) {
      case "empty-command":
        throw new CommandRefusal("A local server needs a command to run");
      case "empty-url":
        throw new CommandRefusal("A remote server needs a URL");
      case "two-credentials":
        throw new CommandRefusal(
          "A remote server takes one credential — drop the Authorization header or the bearer token",
        );
    }
    return composeMcpServerFile(draft.body);
  }

  /** The draft a stored row holds, or the refusal that it holds none. */
  function draftOf(row: LibraryMcpServer): McpServerDraft & Pick<McpLibraryRow, "login"> {
    const verdict = parseMcpServerFile(row.content);
    if (verdict.kind === "malformed") {
      throw new CommandRefusal(
        `"${row.name}" cannot be edited here — ${verdict.reason}. Edit its file directly.`,
      );
    }
    return { name: row.name, body: verdict.body, ...(row.login && { login: row.login }) };
  }

  // Every method is `async` so a refusal reaches the caller the same way a
  // backend failure does — as a rejection.
  return {
    list: async (scope) =>
      (await rows(scope)).map((row) => ({
        scope: row.scope,
        name: row.name,
        verdict: parseMcpServerFile(row.content),
        ...(row.login && { login: row.login }),
      })),

    read: async (scope, name) => draftOf((await library(scope)).existing(name)),

    create: async (scope, draft, writer) => {
      requireAuthorable(draft.name);
      const content = authoredFile(draft);
      await writeThenNotify(() => ports.storage.save(scope, draft.name, content, true, writer), {
        added: { scope, name: draft.name },
      });
    },

    update: async (scope, draft, writer) => {
      const stored = (await library(scope)).existing(draft.name);
      if ("shareConnection" in draft) {
        const content = authoredFile({
          name: draft.name,
          body: { ...draftOf(stored).body, shareConnection: draft.shareConnection },
        });
        return writeThenNotify(() => ports.storage.save(scope, draft.name, content, false, writer, stored.content));
      }
      const content = authoredFile(draft);
      await writeThenNotify(() => ports.storage.save(scope, draft.name, content, false, writer));
    },

    rename: async (scope, from, to, writer) => {
      requireAuthorable(to);
      const scoped = await library(scope);
      scoped.existing(from);
      scoped.requireFree(to);
      await writeThenNotify(() => ports.storage.rename(scope, from, to, writer), {
        removed: { scope, name: from }, added: { scope, name: to },
      });
    },

    remove: async (scope, name, writer) => {
      (await library(scope)).existing(name);
      await writeThenNotify(() => ports.storage.remove(scope, name, writer), { removed: { scope, name } });
    },

    subscribe: notifier.subscribe,

    /**
     * The workspace's effective set: every global server, then the
     * workspace's own, a workspace entry replacing a global one of the same
     * name — the library's precedence rule, decided once here. A file the
     * codec cannot read is skipped with a warning rather than failing the
     * spawn — and skipped BEFORE the merge, so a broken workspace twin does
     * not also cost the pane the global server it was meant to replace.
     */
    serversFor: async (workspaceId) => {
      const all = await rows();
      const readable = (scope: McpScope) =>
        all
          .filter((row) => sameMcpScope(row.scope, scope))
          .flatMap((row) => {
            const verdict = parseMcpServerFile(row.content);
            if (verdict.kind === "malformed") {
              log.warn("web:mcp", `library server "${row.name}" not injected: ${verdict.reason}`);
              return [];
            }
            return [{ name: row.name, body: verdict.body, scope: row.scope }];
          });
      const effective = new Map<string, McpServerDraft & { scope: McpScope }>();
      for (const server of readable({ kind: "global" })) effective.set(server.name, server);
      for (const server of readable({ kind: "workspace", wsId: workspaceId })) {
        effective.set(server.name, server);
      }
      const servers: McpInjectable[] = [...effective.values()].map((server) => ({
        ...injectableOf(server.name, server.body),
        ...(server.scope.kind === "workspace" && { workspace: server.scope.wsId }),
      }));
      // Two servers naming one variable would leave the pane with whichever
      // value was written last — worth a line in the log, since the losing
      // server will simply fail to authenticate.
      const seen = new Map<string, string>();
      for (const { spec, env } of servers) {
        for (const [variable] of env) {
          const other = seen.get(variable);
          if (other !== undefined && other !== spec.name) {
            log.warn(
              "web:mcp",
              `servers "${other}" and "${spec.name}" both set ${variable}; the latter wins`,
            );
          }
          seen.set(variable, spec.name);
        }
      }
      return servers;
    },
  };
}
