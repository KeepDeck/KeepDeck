import type { CommandInfo, CommandRegistry, CommandResult, RawArgs } from "../../domain/commands";
import type { AgentLifecycle, Workspace } from "../../domain/deck";
import { toolNameOf, type McpBound, type McpCaller, type McpOutcome } from "../../domain/mcp";
import { commandFailed, CommandRefusal, toolAccessDenied } from "../../presentation/commandFailure";
import { checkedArgs, validateArgs } from "../commands/args";
import { agentCaller } from "../tasks/boardCaller";
import type { BuiltinCaller, BuiltinTool } from "./builtinToolCatalog";
import { nativeGit } from "./gitTools";
import { builtinTools } from "./builtinTools";
import type { McpPaneIdentity } from "./paneIdentity";

export interface BuiltinAccess {
  workspaces(): readonly Workspace[];
  liveSession(pane: string): number | null;
  shared(pane: string): boolean;
  panel?(pane: string): "terminal" | "worker" | undefined;
  reachOf(pane: string): AgentLifecycle | null;
  activation(owner: string): symbol | undefined;
  epoch?(caller: BuiltinCaller): string | undefined;
}

// A shared server can publish one terminal's catalog to every other terminal.
// Only a service adapter attesting this particular session can use that path.
function placement(access: BuiltinAccess, admitted: McpCaller) {
  const { pane: paneId, session } = admitted;
  if (session == null || access.liveSession(paneId) !== session ||
      access.reachOf(paneId)?.kind !== "running" ||
      (access.shared(paneId) && admitted.viaService !== true)) return null;
  const placed = agentCaller(access.workspaces(), paneId);
  if (!placed || placed.workspace.archived) return null;
  const { workspace, pane, team } = placed;
  const caller: BuiltinCaller = Object.freeze({
    assignmentUuid: pane.team.assignmentUuid,
    paneId, session, conversation: pane.session?.id ?? null, agentType: pane.agentType,
    workspaceId: workspace.id, workspaceInstance: workspace.instance,
    teamId: team.id, role: pane.team.role, roleId: pane.team.roleId,
  });
  return { caller, seat: pane.team };
}

function denied(): CommandResult {
  return { ok: false, error: { code: "not-permitted", message: toolAccessDenied } };
}

// Visibility is local to one declaration. A faulty check grants nothing
// and must not break discovery or execution of the other commands.
function visible(tool: BuiltinTool, caller: BuiltinCaller): boolean {
  try {
    return tool.visible(caller) === true;
  } catch {
    return false;
  }
}

async function invoke(
  tool: BuiltinTool,
  raw: RawArgs,
  caller: BuiltinCaller,
  current: () => boolean,
  native: () => boolean,
): Promise<McpOutcome> {
  const problems = validateArgs([...tool.args], raw);
  if (problems.length) return { ok: false, error: { code: "invalid-args", message: problems.join("; ") } };
  const args = Object.freeze(checkedArgs(raw));
  const revoked = new CommandRefusal(toolAccessDenied);
  function assertCurrent() {
    if (!current() || tool.authorize(caller, args) !== true) throw revoked;
  }
  let outcome: CommandResult;
  try {
    assertCurrent();
    const value = await tool.run(args, caller, assertCurrent);
    outcome = { ok: true, value: value ?? null };
  } catch (error) {
    if (error === revoked) return denied();
    outcome = { ok: false, error: { code: "failed", message: error instanceof CommandRefusal ? error.message : commandFailed } };
  }
  // Both the value and an intentional refusal can describe a protected resource.
  return () => {
    try {
      assertCurrent();
      if (outcome.ok && outcome.value === nativeGit) {
        return native() ? { ok: true, value: null } : denied();
      }
      return outcome;
    } catch {
      return denied();
    }
  };
}

const reserved = new Map(builtinTools.map((tool) => [toolNameOf(tool.id), tool]));

/** One binding per request. A list never lends its authority to a later call.
 * The UI registry has no reference to a static handler, even for equal ids. */
export function bindCommands(
  registry: CommandRegistry,
  admission: McpCaller,
  pane: McpPaneIdentity,
  access?: BuiltinAccess,
): McpBound {
  const admitted = Object.freeze({ ...admission });
  const offered = new Map<string, (raw: RawArgs) => Promise<McpOutcome>>();
  return {
    list() {
      const collisions = new Set<string>();
      const list = registry.list().filter((command) => {
        if (command.plugin !== undefined) return true;
        const name = toolNameOf(command.id);
        if (!reserved.has(name)) return true;
        // Even a hidden tool reserves its name. Never fall back to a
        // colliding system command registered outside the build's set.
        collisions.add(name);
        return false;
      });
      offered.clear();
      if (!access || !reserved.size) return list;
      const initial = placement(access, admitted);
      if (!initial) return list;
      const { caller, seat } = initial;
      for (const [name, tool] of reserved) {
        const activation = access.activation(tool.owner);
        if (!activation || collisions.has(name) || !visible(tool, caller)) continue;
        const current = () => {
          const now = placement(access, admitted);
          return now !== null && now.seat === seat &&
            now.caller.workspaceInstance === caller.workspaceInstance &&
            now.caller.workspaceId === caller.workspaceId && now.caller.teamId === caller.teamId &&
            now.caller.role === caller.role && now.caller.roleId === caller.roleId &&
            now.caller.agentType === caller.agentType && now.caller.conversation === caller.conversation &&
            access.activation(tool.owner) === activation && visible(tool, now.caller);
        };
        const info: CommandInfo = { id: tool.id, title: tool.title, args: [...tool.args] };
        list.push(info);
        const epoch = access.epoch?.(caller);
        offered.set(tool.id, (raw) => invoke(tool, raw, caller, current, () => {
          if (!admitted.admitNative || !epoch || access.epoch?.(caller) !== epoch) return false;
          admitted.admitNative(name, epoch);
          return true;
        }));
      }
      return list;
    },
    async execute(id, args) {
      if (reserved.has(toolNameOf(id))) return offered.get(id)?.(args) ?? denied();
      return registry.execute(id, args, {
        kind: "external", client: "mcp", pane,
        ...(id === "mail.inbox" && admitted.session != null ? { session: admitted.session } : {}),
      });
    },
  };
}
