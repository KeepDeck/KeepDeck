import { errorMessage } from "@keepdeck/plugin-api";
import type { Workspace } from "../../domain/deck";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import { heldBoard, taskByKey } from "../../presentation/tasks/boardView";
import { personCaller } from "./boardCaller";
import type { BoardAccess } from "./useBoardDialog";

export interface TaskGuard {
  life: number;
  uid: string | null;
}

/** A person's write always names the roster of the destination of a
 * creation or the team of the task itself, even from another team's list.
 * Existing board commands can ask the board to explain a vanished key. */
export async function personIntent(
  access: BoardAccess, workspace: Workspace, op: Op, fallbackTeam?: string, guard?: TaskGuard,
): Promise<Asked> {
  const view = access.feed.view(workspace.id);
  const board = heldBoard(view);
  const task = op.kind !== "create" && board ? taskByKey(board, op.id) : undefined;
  if (guard && (guard.life !== view?.life || guard.uid !== (task?.head.uid ?? null))) return { kind: "not-sent" };
  const team = op.kind === "create" ? op.task.teamId : task?.head.teamId ?? fallbackTeam;
  if (!team) return { kind: "not-sent" };
  const caller = personCaller(workspace, team);
  try {
    return await access.doors.intent(caller.source, caller.asker, caller.roster, op, guard);
  } catch (error) {
    access.warn(`tasks: an intent on ${workspace.id} was not answered — ${errorMessage(error)}`);
    return { kind: "unanswered" };
  }
}
