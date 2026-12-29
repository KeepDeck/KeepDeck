import {
  COMMAND_ARG_TYPES,
  isCommandId,
  type CommandArgs,
  type CommandArgSpec,
} from "@keepdeck/plugin-api";
import type { WorkspaceInstance } from "../../domain/workspaceInstance";
import { toolNameOf } from "../../domain/mcp";
import { builtinCatalog } from "../../plugins/host/enabledPolicy";

/** Snapshot constructed from the admitted terminal and the current deck. */
export interface BuiltinCaller {
  readonly paneId: string;
  readonly session: number;
  readonly conversation: string | null;
  readonly agentType: string;
  readonly workspaceId: string;
  readonly workspaceInstance: WorkspaceInstance;
  readonly teamId: string;
  readonly role: string;
  readonly roleId: string | null;
  readonly assignmentUuid?: string;
}

/** Host-only declarations. Visibility grants no resource access. The owner
 * checks the actual target in its domain and calls assertCurrent after any
 * await before committing an effect. No PluginContext receives this port. */
export interface BuiltinTool {
  readonly owner: string;
  readonly id: string;
  readonly title: string;
  readonly args: readonly Readonly<CommandArgSpec>[];
  readonly visible: (caller: BuiltinCaller) => boolean;
  readonly authorize: (caller: BuiltinCaller, args: Readonly<CommandArgs>) => boolean;
  readonly run: (args: Readonly<CommandArgs>, caller: BuiltinCaller, assertCurrent: () => void) => unknown;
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
  const tools = entries.map(({ owner, id, title, args, visible, authorize, run }) => {
    if (!builtinCatalog.has(owner)) throw new Error(`Unknown built-in owner "${owner}"`);
    if (!title.trim() || [visible, authorize, run].some((fn) => typeof fn !== "function")) {
      throw new Error(`Incomplete MCP tool "${id}"`);
    }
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
    return Object.freeze({ owner, id, title, args: Object.freeze(schema), visible, authorize, run });
  });
  checkToolNames(tools.map((tool) => tool.id));
  return Object.freeze(tools);
}
