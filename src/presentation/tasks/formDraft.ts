/**
 * What the new-task form holds and what it hands the board — mapped here,
 * with the defaults the board publishes, so no component re-spells
 * "normal" or turns an empty pick into the pool on its own.
 */
import type { NewTask } from "../../ipc/generated/tasks/NewTask";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";

export interface TaskDraft {
  title: string;
  body: string;
  /** A role address, or "" for the pool. */
  assignee: string;
  priority: TaskPriority;
  /** Where it starts: ready to take, or parked in the backlog — one of
   * the statuses the board makes tasks in. */
  status: TaskStatus;
  /** Work, or an epic. */
  kind: TaskKind;
  /** The epic it goes under (a key), or "" for none — work only. */
  parent: string;
}

/** An empty draft, at the priority a new task takes unless told. */
export function emptyDraft(defaultPriority: TaskPriority): TaskDraft {
  return { title: "", body: "", assignee: "", priority: defaultPriority, status: "todo", kind: "task", parent: "" };
}

/** A draft as the form opens on a board whose new tasks take
 * `defaultPriority`: empty, or in the epic it was opened in. */
export function draftUnder(epic: string | null, defaultPriority: TaskPriority): TaskDraft {
  const empty = emptyDraft(defaultPriority);
  return epic === null ? empty : { ...empty, parent: epic };
}

/** Whether the draft asks for an epic, on a board whose kinds that go
 * under one are `underEpic`. */
export function takesAnEpicOn(draft: Pick<TaskDraft, "kind">, underEpic: readonly TaskKind[]): boolean {
  return underEpic.includes(draft.kind);
}

/** What a picker's value means: its empty pick is none — no assignee
 * (the pool), no epic. The one reading, for every picker that offers none. */
export function pickedOrNone(value: string): string | null {
  return value === "" ? null : value;
}

/** The assignee a picker's value means: an empty pick is the pool. */
export function assigneeOf(value: string): string | null {
  return pickedOrNone(value);
}

/** The new task the draft asks the board for, on a board whose kinds that
 * go under an epic are `underEpic`. */
export function newTaskOf(draft: TaskDraft, underEpic: readonly TaskKind[]): Omit<NewTask, "teamId"> {
  return {
    title: draft.title,
    body: draft.body,
    assignee: assigneeOf(draft.assignee),
    priority: draft.priority,
    status: draft.status,
    kind: draft.kind,
    // An epic picked, then the kind turned to epic: an epic goes under none.
    ...(takesAnEpicOn(draft, underEpic) && pickedOrNone(draft.parent) !== null ? { parent: draft.parent } : {}),
  };
}
