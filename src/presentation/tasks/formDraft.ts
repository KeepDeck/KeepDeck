/**
 * What the new-task form holds and what it hands the board — mapped here,
 * with the defaults the board publishes, so no component re-spells
 * "normal" or turns an empty pick into the pool on its own.
 */
import type { NewTask } from "../../ipc/generated/tasks/NewTask";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { FormPick } from "./picks";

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
  /** Its labels, as the board keeps them. */
  labels: readonly string[];
  /** The tasks it waits on, by key. */
  blockedBy: readonly string[];
  /** The artifacts attached, by slug. */
  artifacts: readonly string[];
}

/** An empty draft, at the priority a new task takes unless told. */
export function emptyDraft(defaultPriority: TaskPriority): TaskDraft {
  return { title: "", body: "", assignee: "", priority: defaultPriority, status: "todo", kind: "task", parent: "", labels: [], blockedBy: [], artifacts: [] };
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

/** The epic the draft goes under, by key, or null. One picked before the
 * kind was turned to epic is not it: an epic goes under none. */
export function epicOn(draft: Pick<TaskDraft, "kind" | "parent">, underEpic: readonly TaskKind[]): string | null {
  return takesAnEpicOn(draft, underEpic) ? pickedOrNone(draft.parent) : null;
}

/** `list` with `value` taken off, when it was `chosen`, else put on once. */
function toggled(list: readonly string[], value: string, chosen: boolean): readonly string[] {
  if (chosen) return list.filter((other) => other !== value);
  return list.includes(value) ? list : [...list, value];
}

/** The draft once `value` was pressed in the window of `pick`, `chosen` as
 * it stood there. The board hears of it only at Create, so it is here that
 * one label more than `maxLabels` is not taken. */
export function draftAfterPick(draft: TaskDraft, pick: FormPick, value: string, chosen: boolean, maxLabels: number): TaskDraft {
  switch (pick) {
    case "epic":
      return { ...draft, parent: value };
    case "assignee":
      return { ...draft, assignee: value };
    case "label":
      return !chosen && draft.labels.length >= maxLabels ? draft : { ...draft, labels: toggled(draft.labels, value, chosen) };
    case "blocked-by":
      return { ...draft, blockedBy: toggled(draft.blockedBy, value, chosen) };
    case "artifact":
      return { ...draft, artifacts: toggled(draft.artifacts, value, chosen) };
  }
}

/** The assignee a picker's value means: an empty pick is the pool. */
export function assigneeOf(value: string): string | null {
  return pickedOrNone(value);
}

/** The new task the draft asks the board for, on a board whose kinds that
 * go under an epic are `underEpic`. */
export function newTaskOf(draft: TaskDraft, underEpic: readonly TaskKind[]): Omit<NewTask, "teamId"> {
  const parent = epicOn(draft, underEpic);
  return {
    title: draft.title,
    body: draft.body,
    assignee: assigneeOf(draft.assignee),
    priority: draft.priority,
    status: draft.status,
    kind: draft.kind,
    ...(parent === null ? {} : { parent }),
    ...(draft.labels.length === 0 ? {} : { labels: [...draft.labels] }),
    ...(draft.blockedBy.length === 0 ? {} : { blockedBy: [...draft.blockedBy] }),
    ...(draft.artifacts.length === 0 ? {} : { artifacts: [...draft.artifacts] }),
  };
}
