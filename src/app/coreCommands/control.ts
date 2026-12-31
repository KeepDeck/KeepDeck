import { CommandRefusal } from "../../presentation/commandFailure";
import type { CommandSource } from "../../domain/commands";
import type { Workspace } from "../../domain/deck";
import type { Asker } from "../../ipc/generated/shell/Asker";
import { CONTROL_WORDS } from "../../presentation/agentControlWords";
import { controlRefusalWords } from "../../presentation/rosterWords";
import { commandAsker } from "../asker";
import type { CoreCommandDeps } from ".";

/** Who asks a command that starts or controls agents: the person, for a
 * plugin, or the agent in the pane the call came from. An outside call no
 * pane on the deck holds manages nothing. */
export function managerOf(source: CommandSource, workspaces: readonly Workspace[]): Asker {
  const asker = commandAsker(source, workspaces);
  if (asker === null) throw new CommandRefusal(CONTROL_WORDS.notAPane);
  return asker;
}

/**
 * What a command that controls agents acts on, once whoever calls may
 * control the team it is on, and who that is. Every such command finds its
 * target through here, so none can act before the role catalog has judged
 * the caller. `still` is for after a wait, this one's own first: it finds
 * the target anew, and refuses when the caller, or the team of the target,
 * is no longer what was judged.
 */
export async function controlled<Target extends { teamId: string }>(
  deps: Pick<CoreCommandDeps, "deck" | "judgeControl">,
  source: CommandSource,
  find: () => Target,
): Promise<Target & { asker: Asker; still: () => Target }> {
  const asker = managerOf(source, deps.deck().workspaces);
  const { teamId } = find();
  const refusal = await deps.judgeControl(asker, teamId);
  if (refusal !== null) throw new CommandRefusal(controlRefusalWords(refusal));
  const still = () => {
    const now = commandAsker(source, deps.deck().workspaces);
    const target = now !== null && sameAsker(now, asker) ? find() : null;
    if (target?.teamId !== teamId) throw new CommandRefusal(CONTROL_WORDS.moved);
    return target;
  };
  return { ...still(), asker, still };
}

function sameAsker(a: Asker, b: Asker): boolean {
  if (a.kind === "user" || b.kind === "user") return a.kind === b.kind;
  return a.teamId === b.teamId && a.seat.address === b.seat.address && a.seat.roleId === b.seat.roleId;
}
