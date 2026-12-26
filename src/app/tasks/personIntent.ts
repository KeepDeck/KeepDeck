import { errorMessage } from "@keepdeck/plugin-api";
import type { Workspace } from "../../domain/deck";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { IntentGuard } from "../../ipc/generated/tasks/IntentGuard";
import type { Op } from "../../ipc/generated/tasks/Op";
import { heldBoard, taskByKey } from "../../presentation/tasks/boardView";
import { personCaller } from "./boardCaller";
import type { BoardAccess } from "./useBoardDialog";

/** A person's write always names the roster of the destination of a
 * creation or the team of the task itself, even from another team's list. */
export async function personIntent(
  access: BoardAccess, workspace: Workspace, op: Op, guard: IntentGuard,
): Promise<Asked> {
  const view = access.feed.view(workspace.id);
  const board = heldBoard(view);
  const task = op.kind !== "create" && board ? taskByKey(board, op.id) : undefined;
  if (guard.life !== view?.life || guard.uid !== (task?.head.uid ?? null) || guard.teamId !== task?.head.teamId) return { kind: "not-sent" };
  const team = op.kind === "create" ? op.task.teamId : task?.head.teamId;
  if (!team) return { kind: "not-sent" };
  const caller = personCaller(workspace, team);
  try {
    return await access.doors.intent(caller.source, caller.asker, caller.roster, op, guard);
  } catch (error) {
    access.warn(`tasks: an intent on ${workspace.id} was not answered — ${errorMessage(error)}`);
    return { kind: "unanswered" };
  }
}
