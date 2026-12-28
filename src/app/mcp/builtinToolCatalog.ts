import {
  COMMAND_ARG_TYPES,
  isCommandId,
  type CommandArgs,
  type CommandArgSpec,
} from "@keepdeck/plugin-api";
import type { CommandSource } from "../../domain/commands";
import { toolNameOf } from "../../domain/mcp";
import { builtinCatalog } from "../../plugins/host/enabledPolicy";

/** Host code only. The agent port must authorize the owner and supply the
 * bound caller before invoking the handler. No PluginContext receives it. */
export interface BuiltinTool {
  readonly owner: string;
  readonly id: string;
  readonly title: string;
  readonly args: readonly Readonly<CommandArgSpec>[];
  readonly run: (args: CommandArgs, caller: Extract<CommandSource, { kind: "external" }>) => unknown;
}

/** All registered system commands reserve their wire names, even when the
 * feature that owns them is off. Check the actual projection before syntax
 * so a collision still fails if the id grammar ever widens. */
export function checkToolNames(ids: readonly string[]): Iterable<string> {
  const names = new Map<string, string>();
  for (const id of ids) {
    const name = toolNameOf(id);
    const previous = names.get(name);
    if (previous !== undefined) throw new Error(`MCP name "${name}" shared by "${previous}" and "${id}"`);
    names.set(name, id);
  }
  for (const id of ids) {
    if (!isCommandId(id)) throw new Error(`Invalid MCP command id "${id}"`);
  }
  return names.keys();
}

/** Snapshot each schema together with its handler. No reference to a
 * mutable declaration or argument bag survives assembly. */
export function defineBuiltinTools(entries: readonly BuiltinTool[]): readonly BuiltinTool[] {
  const tools = entries.map(({ owner, id, title, args, run }) => {
    if (!builtinCatalog.has(owner)) throw new Error(`Unknown built-in owner "${owner}"`);
    if (!title.trim() || typeof run !== "function") throw new Error(`Incomplete MCP tool "${id}"`);
    const seen = new Set<string>();
    const schema = args.map(({ name, type, description, required }) => {
      if (!name.trim() || name in Object.prototype || seen.has(name) ||
          !COMMAND_ARG_TYPES.includes(type) || typeof description !== "string" ||
          (required !== undefined && typeof required !== "boolean")) {
        throw new Error(`Invalid or duplicate argument "${name}" of "${id}"`);
      }
      seen.add(name);
      return Object.freeze({ name, type, description, required });
    });
    return Object.freeze({ owner, id, title, args: Object.freeze(schema), run });
  });
  checkToolNames(tools.map((tool) => tool.id));
  return Object.freeze(tools);
}
