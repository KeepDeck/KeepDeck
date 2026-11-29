import type { ArgSpec, CommandArgs, RawArgs } from "./args";
import { checkedArgs, validateArgs } from "./args";
import { errorMessage, isCommandId } from "@keepdeck/plugin-api";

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

/** A command as invokers see it — the spec minus its handler. */
export interface CommandInfo {
  id: string;
  title: string;
  args: ArgSpec[];
  /** The plugin that registered it; absent for the deck's own. */
  plugin?: string;
}

/** Who asked. Journaled with every call — the voice history reads it, and
 * an audit trail needs it verbatim. A `plugin` asks on the person's
 * gesture, within what its manifest was consented to; an `external` caller
 * is an agent in a pane. The `external` arm arrived WITH its transport, as
 * its removal note asked: the MCP socket mints it, and nothing else may
 * (`client` is that transport's name). Its door admits a caller per
 * request, by the pane it runs in. There is no third: what the app does by
 * itself it does without a command. */
export type CommandSource =
  | { kind: "plugin"; pluginId: string }
  | {
      kind: "external";
      /** The transport that minted the call. */
      client: string;
      /** The pane whose agent is calling. Always there: the socket door
       * refuses a caller that is no live pane's before anything runs
       * (src-tauri/src/mcp/bridge.rs). `label` snapshots how the pane read at
       * call time, so the journal stays readable after it is renamed or
       * closed. */
      pane: { id: string; workspaceId: string; label: string };
    };

export type CommandError =
  | { code: "unknown-command"; message: string }
  | { code: "invalid-args"; message: string }
  | { code: "failed"; message: string };

export type CommandResult =
  | { ok: true; value: unknown }
  | { ok: false; error: CommandError };

export interface JournalEntry {
  seq: number;
  at: number;
  source: CommandSource;
  commandId: string;
  args: RawArgs;
  outcome: "ok" | "error";
  error?: CommandError;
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

const JOURNAL_CAP = 200;

export function createCommandRegistry(
  opts: {
    now?: () => number;
    journalCap?: number;
    /** Where a throwing `onDidExecute` listener is reported (the composition
     * root passes the app log). The registry never lets one alter a command's
     * outcome, so without a reporter the throw would be silent. */
    onListenerError?: (error: unknown) => void;
  } = {},
): CommandRegistry {
  const now = opts.now ?? Date.now;
  const cap = opts.journalCap ?? JOURNAL_CAP;
  const onListenerError = opts.onListenerError ?? (() => {});
  const commands = new Map<string, CommandSpec>();
  const journal: JournalEntry[] = [];
  const listeners = new Set<(entry: JournalEntry) => void>();
  let seq = 0;

  function record(
    source: CommandSource,
    commandId: string,
    args: RawArgs,
    error?: CommandError,
  ): void {
    const entry: JournalEntry = {
      seq: ++seq,
      at: now(),
      source,
      commandId,
      args,
      outcome: error ? "error" : "ok",
      ...(error ? { error } : {}),
    };
    journal.push(entry);
    if (journal.length > cap) journal.splice(0, journal.length - cap);
    // A listener observes an outcome that has already happened — its throw
    // must not alter it. Unguarded, a throw on the success path would land in
    // `execute`'s catch, re-record the finished command as `error` and flip
    // the return to `{ok:false}`; on the refusal paths (which record outside
    // the try) it would reject the promise, breaking the "returns a result"
    // contract. Per-listener, so one broken subscriber doesn't starve the
    // rest.
    for (const cb of [...listeners]) {
      try {
        cb(entry);
      } catch (error) {
        try {
          onListenerError(error);
        } catch {
          // A reporter that throws reports nothing — but it must not re-open
          // the very hole this guard closes.
        }
      }
    }
  }

  return {
    register(spec) {
      if (!isCommandId(spec.id))
        throw new Error(`invalid command id "${spec.id}"`);
      if (commands.has(spec.id))
        throw new Error(`command "${spec.id}" is already registered`);
      commands.set(spec.id, spec);
      return () => {
        // Only the surviving registration may unregister; a disposed early
        // copy must not tear down a later legitimate one.
        if (commands.get(spec.id) === spec) commands.delete(spec.id);
      };
    },

    has: (id) => commands.has(id),

    list: () =>
      [...commands.values()].map((s) => ({
        id: s.id,
        title: s.title,
        args: s.args,
        ...(s.plugin !== undefined && { plugin: s.plugin }),
      })),

    async execute(id, args, source) {
      const spec = commands.get(id);
      if (!spec) {
        const error: CommandError = {
          code: "unknown-command",
          message: `no command "${id}"`,
        };
        record(source, id, args, error);
        return { ok: false, error };
      }
      const problems = validateArgs(spec.args, args);
      if (problems.length > 0) {
        const error: CommandError = {
          code: "invalid-args",
          message: problems.join("; "),
        };
        record(source, id, args, error);
        return { ok: false, error };
      }
      try {
        const value = (await spec.run(checkedArgs(args), source)) ?? null;
        record(source, id, args);
        return { ok: true, value };
      } catch (e) {
        const error: CommandError = {
          code: "failed",
          message: errorMessage(e),
        };
        record(source, id, args, error);
        return { ok: false, error };
      }
    },

    journal: () => journal,

    onDidExecute(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
  };
}
