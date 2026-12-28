import type { Disposable } from "./disposable.ts";

/**
 * The command system — the deck's single "do something" currency. Core
 * features and plugins REGISTER commands; every front-end (voice, MCP,
 * hotkeys, a future palette) INVOKES them by id through the same executor,
 * which validates arguments and journals every attempt.
 *
 * A plugin registers under its own namespace: the manifest declares each
 * command as a contribution (`contributes.commands`, plain entry ids), and
 * the full registry id becomes `<pluginId>.<entryId>` — derived by the host,
 * so a plugin cannot register into someone else's namespace. EXECUTING other
 * namespaces' commands (e.g. the core `agent.*` set) needs a `commands`
 * capability whose patterns cover them; a plugin's own commands are always
 * executable by it.
 */
/** The primitive types an argument takes — the list a decoder checks a
 * declaration against, and the type below. */
export const COMMAND_ARG_TYPES = ["string", "boolean", "number"] as const;

export type CommandArgType = (typeof COMMAND_ARG_TYPES)[number];

/** One declared argument — flat primitives only, exactly what the registry
 * validates a call against and what an external tool schema is built from. */
export interface CommandArgSpec {
  name: string;
  type: CommandArgType;
  required?: boolean;
  description: string;
}

export type CommandArgs = Record<string, string | boolean | number>;

/** A command as invokers see it — no handler crosses the contract. */
export interface CommandInfo {
  id: string;
  title: string;
  args: CommandArgSpec[];
  /** The plugin that registered it, by id; absent for the deck's own. A
   * plugin's command acts for the person, and no agent is offered it. */
  plugin?: string;
}

/** Why a command did not run, or ran and failed: no command of that id;
 * arguments its declaration does not take; a plugin's call its manifest
 * does not cover (`not-permitted`, the plugin's door's own refusal); or
 * the command itself failed. The list a decoder reads a result against,
 * and the type below. */
export const COMMAND_ERROR_CODES = ["unknown-command", "invalid-args", "not-permitted", "failed"] as const;

export interface CommandError {
  code: (typeof COMMAND_ERROR_CODES)[number];
  message: string;
}

export type CommandResult =
  | { ok: true; value: unknown }
  | { ok: false; error: CommandError };

/** What a plugin registers. `id` is the manifest-declared ENTRY id (no
 * dots); the host prefixes the plugin id to form the registry id. */
export interface PluginCommandSpec {
  id: string;
  title: string;
  args: CommandArgSpec[];
  /** The effect. Return value must be serializable; throwing reports
   * `failed`. Exception text stays private to the handler. */
  run(args: CommandArgs): Promise<unknown> | unknown;
}

/**
 * A plugin acts for the person who installed it: on the person's gesture,
 * within what its manifest declares and the install consent showed.
 *
 * - The deck commands it executes (`commands` capability) run as the
 *   person's, beyond the bounds the deck sets an agent's role.
 * - The commands it registers are the person's too, so they are offered to
 *   no agent: the deck's MCP server lists none of them, and refuses one
 *   called by name. A plugin that wants an agent to reach something does it
 *   through the deck's own commands, which judge the agent asking.
 */
export interface PluginCommands {
  /** Register a declared command under the plugin's namespace — the
   * person's to run, never an agent's. */
  register(spec: PluginCommandSpec): Disposable;
  /** Execute a command by FULL registry id (e.g. `workspace.list`, or a
   * plugin's own `<plugin id>.<name>`), as the person. Never throws —
   * refusals and failures come back as a `CommandResult` error, uniform
   * across transports. */
  execute(id: string, args: CommandArgs): Promise<CommandResult>;
  /** Every registered command, for pickers and prompt-building. */
  list(): Promise<CommandInfo[]>;
}
