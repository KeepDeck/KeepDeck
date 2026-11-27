/**
 * What the new-task form holds and what it hands the owner — mapped here,
 * with the domain's own defaults, so no component re-spells "normal" or
 * turns an empty pick into the pool on its own.
 */
import { DEFAULT_PRIORITY, TASK_KINDS, canHaveEpic, type CreateTaskInput, type TaskKind, type TaskPriority } from "../../domain/tasks";
import type { NewTask } from "../../ipc/generated/tasks/NewTask";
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

export const EMPTY_TASK_DRAFT: TaskDraft = emptyDraft(DEFAULT_PRIORITY);

/** A draft as the form opens: empty, or in the epic it was opened in. */
export function draftIn(epic: string | null): TaskDraft {
  return epic === null ? EMPTY_TASK_DRAFT : { ...EMPTY_TASK_DRAFT, parent: epic };
}

/** A draft as the form opens on a board whose new tasks take
 * `defaultPriority`: empty, or in the epic it was opened in. */
export function draftUnder(epic: string | null, defaultPriority: TaskPriority): TaskDraft {
  const empty = emptyDraft(defaultPriority);
  return epic === null ? empty : { ...empty, parent: epic };
}

/** The kinds that go under an epic, as the page's copy of the rules says. */
const UNDER_EPIC: readonly TaskKind[] = TASK_KINDS.filter(canHaveEpic);

/** Whether the draft asks for an epic: the domain's answer for its kind
 * (`canHaveEpic`) — work does; an epic goes under none. */
export function takesAnEpic(draft: Pick<TaskDraft, "kind">): boolean {
  return takesAnEpicOn(draft, UNDER_EPIC);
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

export function taskInputOf(draft: TaskDraft): Omit<CreateTaskInput, "teamId"> {
  return newTaskOf(draft, UNDER_EPIC);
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
