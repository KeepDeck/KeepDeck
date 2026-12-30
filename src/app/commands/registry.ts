import { isCommandId } from "@keepdeck/plugin-api";
import type { CommandError, CommandRegistry, CommandSource, CommandSpec, JournalEntry } from "../../domain/commands";
import { CommandRefusal, commandFailed, unknownCommand } from "../../presentation/commandFailure";
import { checkedArgs, validateArgs } from "./args";

const JOURNAL_CAP = 200;

export function createCommandRegistry(
  opts: {
    now?: () => number;
    journalCap?: number;
    /** Where a throwing `onDidExecute` listener is reported (the composition
     * root passes the app log). The registry never lets one alter a command's
     * outcome, so without a reporter the throw would be silent. */
    onListenerError?: () => void;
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
    commandId: string | null,
    errorCode?: CommandError["code"],
  ): void {
    const entry: JournalEntry = {
      seq: ++seq,
      at: now(),
      source: source.kind === "plugin"
        ? { kind: source.kind, pluginId: source.pluginId }
        : { kind: source.kind, client: source.client, pane: { id: source.pane.id, workspaceId: source.pane.workspaceId } },
      commandId,
      outcome: errorCode ? "error" : "ok",
      ...(errorCode ? { errorCode } : {}),
    };
    journal.push(entry);
    if (journal.length > cap) journal.splice(0, journal.length - cap);
    for (const listener of [...listeners]) void notify(listener, entry);
  }

  // Delivery starts synchronously. A rejected promise, like a throw, cannot
  // change the outcome or invite a caller to repeat a completed operation.
  async function notify(listener: (entry: JournalEntry) => void, entry: JournalEntry) {
    try {
      await listener(entry);
    } catch {
      try {
        await onListenerError();
      } catch {
        // Reporting is best-effort too.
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
          message: unknownCommand,
        };
        record(source, null, error.code);
        return { ok: false, error };
      }
      const problems = validateArgs(spec.args, args);
      if (problems.length > 0) {
        const error: CommandError = {
          code: "invalid-args",
          message: problems.join("; "),
        };
        record(source, id, error.code);
        return { ok: false, error };
      }
      try {
        const value = (await spec.run(checkedArgs(args), source)) ?? null;
        record(source, id);
        return { ok: true, value };
      } catch (e) {
        const error: CommandError = {
          code: "failed",
          message: spec.plugin === undefined && e instanceof CommandRefusal ? e.message : commandFailed,
        };
        record(source, id, error.code);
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
