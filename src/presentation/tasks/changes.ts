/**
 * The changes a person's act on the open task asks the board for, as the
 * board's intents carry them (`TaskChange`). They only say what was asked:
 * whether it passes — a slug already attached, a label kept the board's
 * way, a link that would close a cycle — is the board's to decide.
 */
import type { BlockerSide } from "../../ipc/generated/tasks/BlockerSide";
import type { TaskChange } from "../../ipc/generated/tasks/TaskChange";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";

/** The change that attaches `slug` to `task`. */
export function attachArtifact(task: { artifacts: readonly string[] }, slug: string): TaskChange {
  return { kind: "artifacts", to: [...task.artifacts, slug] };
}

/** The change that takes `slug` off `task`'s attachments. */
export function detachArtifact(task: { artifacts: readonly string[] }, slug: string): TaskChange {
  return { kind: "artifacts", to: task.artifacts.filter((other) => other !== slug) };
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

/** The change that links `task` to `other` as `side` says, and the task it
 * is made on — always the waiting one, whose blockers it sets. */
export function blockerLink(task: Pick<TaskHead, "id">, other: Pick<TaskHead, "id">, side: BlockerSide): { taskId: string; change: TaskChange } {
  return side === "blocked-by" ? { taskId: task.id, change: addBlocker(other.id) } : { taskId: other.id, change: addBlocker(task.id) };
}
