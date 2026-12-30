import type { ArgSpec, CommandArgs, RawArgs } from "./args";
import type { CommandError, CommandInfo, CommandResult } from "@keepdeck/plugin-api";

/**
 * The command registry — the deck's single point of command execution.
 * Everything an actor can DO to the deck is a registered command; core
 * features and plugins contribute them, and every front-end (hotkeys, voice,
 * MCP, a future palette) is just an invoker calling `execute` by id. One
 * executor means one place for validation, permission checks at the
 * transport, and the journal.
 *
 * Registration is EXPLICIT (composition root for core, `activate` for
 * plugins) — a duplicate id is a programmer error and throws, matching how
 * the other register* surfaces behave.
 */
export interface CommandSpec {
  id: string;
  /** Human-readable name, shown in journals/pickers and to external clients. */
  title: string;
  args: ArgSpec[];
  /** The effect. `source` is who invoked it (host / a plugin / an external
   * client) — a handler that scopes to the caller reads it (e.g. `settings.open`
   * lands on the calling plugin's own section); most ignore it. A returned
   * value must be serializable — it crosses plugin RPC and external
   * transports verbatim. Throwing reports `failed`. */
  run(args: CommandArgs, source: CommandSource): Promise<unknown> | unknown;
  /** The plugin that registered it, by id; absent for the deck's own. Set
   * by the plugin's port, the one door a plugin registers through — never
   * read off the id. A plugin's command acts for the person, so it is never
   * offered to an agent. */
  plugin?: string;
}

/** A command as invokers see it — the spec minus its handler; its result
 * and its errors. Declared once, in the plugin contract, which every
 * invoker — a plugin, the MCP projection — reads them by. */
export type { CommandError, CommandInfo, CommandResult };

/** The host supplies the identity for each call. A plugin acts on the
 * person's gesture. Only the MCP socket admits an external caller. */
export type CommandSource =
  | { kind: "plugin"; pluginId: string }
  | {
      kind: "external";
      /** The transport that minted the call. */
      client: string;
      /** Admitted PTY for session-bound mail. Never copied to the journal. */
      session?: number;
      /** The pane whose agent is calling. Always there: the socket door
       * refuses a caller that is no live pane's before anything runs
       * (src-tauri/src/mcp/bridge.rs). Handlers may use the current label.
       * The journal keeps stable IDs only. */
      pane: { id: string; workspaceId: string; label: string };
    };

export interface JournalEntry {
  seq: number;
  at: number;
  source:
    | { kind: "plugin"; pluginId: string }
    | { kind: "external"; client: string; pane: { id: string; workspaceId: string } };
  /** Only a registered identity is safe to retain. The request, its
   * arguments and diagnostic text can contain private code or credentials. */
  commandId: string | null;
  outcome: "ok" | "error";
  errorCode?: CommandError["code"];
}

export interface CommandRegistry {
  /** Add a command. Returns its unregister. Throws on an invalid or
   * duplicate id — both are wiring bugs, not runtime conditions. */
  register(spec: CommandSpec): () => void;
  has(id: string): boolean;
  list(): CommandInfo[];
  execute(
    id: string,
    args: RawArgs,
    source: CommandSource,
  ): Promise<CommandResult>;
  /** Newest-last view of recent calls, rejections included — an attempt that
   * failed validation is exactly what an audit wants to see. */
  journal(): readonly JournalEntry[];
  /** Fires after every execute with its journal entry. */
  onDidExecute(cb: (entry: JournalEntry) => void): () => void;
}
