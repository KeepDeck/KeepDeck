/**
 * The changes a person's act on the open task asks the board for, as the
 * board's intents carry them (`TaskChange`). They only say what was asked:
 * whether it passes — a slug already attached, a label kept the board's
 * way, a link that would close a cycle — is the board's to decide.
 */
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { TaskChange } from "../../ipc/generated/tasks/TaskChange";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { assigneeOf, pickedOrNone } from "./formDraft";
import type { MadeAs } from "./linkView";
import type { PaletteKind } from "./picks";
import { isPriority, isStatus } from "./words";

/** The change that attaches the artifact `slug` to a task: it alone, never
 * the list as the page holds it — one attached meanwhile would be lost. */
export function attachArtifact(slug: string): TaskChange {
  return { kind: "addArtifact", id: slug };
}

/** The change that takes the artifact `slug` off a task. */
export function detachArtifact(slug: string): TaskChange {
  return { kind: "removeArtifact", id: slug };
}

/** The change that makes a task wait on `id` as well. */
export function addBlocker(id: string): TaskChange {
  return { kind: "addBlocker", id };
}

/** The change that lets a task stop waiting on `id`. */
export function removeBlocker(id: string): TaskChange {
  return { kind: "removeBlocker", id };
}

/** The change that puts `label` on a task. */
export function addLabel(label: string): TaskChange {
  return { kind: "addLabel", label };
}

/** The change that takes `label` off a task. */
export function removeLabel(label: string): TaskChange {
  return { kind: "removeLabel", label };
}

/** A change, and the task it is made on. */
export interface TaskChangeOn {
  taskId: string;
  change: TaskChange;
}

/** The change that links `task` to `other` as `side` says, made always on
 * the waiting one, whose blockers it sets. */
export function blockerLink(task: string, other: string, side: BlockerSide): TaskChangeOn {
  return side === "blocked-by" ? { taskId: task, change: addBlocker(other) } : { taskId: other, change: addBlocker(task) };
}

/** A new task of the title `title`, linked to `task` as said, on its team:
 * made and linked in one act, or neither. */
export function linkedTask(task: Pick<TaskHead, "id" | "teamId">, as: MadeAs, title: string, uid: string): Op {
  const made = { title, teamId: task.teamId };
  return as === "subtask" ? { kind: "create", task: { ...made, parent: task.id }, uid } : { kind: "create", task: made, uid, blocks: task.id };
}

/** What a press on the row `value` of the pick `palette` on `task`'s card
 * asks for: the one picked, or a row on or off again — `chosen` as it stood.
 * A link under Unblocks and a task of the epic change the other task. Null
 * for a status or a priority there is none of. */
export function pickedChange(task: string, palette: PaletteKind, value: string, chosen: boolean): TaskChangeOn | null {
  switch (palette) {
    case "status":
      return isStatus(value) ? { taskId: task, change: { kind: "status", to: value } } : null;
    case "priority":
      return isPriority(value) ? { taskId: task, change: { kind: "priority", to: value } } : null;
    case "parent":
      return { taskId: task, change: { kind: "parent", to: pickedOrNone(value) } };
    case "assignee":
      return { taskId: task, change: { kind: "assign", assignee: assigneeOf(value) } };
    case "label":
      return { taskId: task, change: chosen ? removeLabel(value) : addLabel(value) };
    case "artifact":
      return { taskId: task, change: chosen ? detachArtifact(value) : attachArtifact(value) };
    case "blocked-by":
      return chosen ? { taskId: task, change: removeBlocker(value) } : blockerLink(task, value, palette);
    case "blocks":
      return chosen ? { taskId: value, change: removeBlocker(task) } : blockerLink(task, value, palette);
    case "epic-task":
      return { taskId: value, change: { kind: "parent", to: chosen ? null : task } };
  }
}
