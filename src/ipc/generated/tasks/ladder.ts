// Written by the tasks crate's test `the_ladder_is_written_beside_the_exported_types`. Do not edit.
import type { TaskKind } from "./TaskKind";
import type { TaskPriority } from "./TaskPriority";
import type { TaskStatus } from "./TaskStatus";

/** Every kind a task may be. */
export const TASK_KINDS: readonly TaskKind[] = ["task", "epic"];

/** Every priority a task may have, highest first. */
export const TASK_PRIORITIES: readonly TaskPriority[] = ["high", "normal", "low"];

/** Every status, in ladder order. */
export const TASK_STATUSES: readonly TaskStatus[] = ["backlog", "todo", "in-progress", "blocked", "review", "done", "cancelled"];

/** Those of work not finished, in ladder order. */
export const OPEN_STATUSES: readonly TaskStatus[] = ["backlog", "todo", "in-progress", "blocked", "review"];

/** How much a task's fields hold: a text in characters, the labels in number, each label in characters. */
export const CAPS = { title: 120, body: 8192, comment: 4000, labels: 5, label: 24 } as const;

/** The assignee's own steps: whoever runs the board's and the person's too. */
export const WORKER_STEPS: readonly (readonly [TaskStatus, TaskStatus])[] = [["backlog", "todo"], ["todo", "backlog"], ["todo", "in-progress"], ["in-progress", "blocked"], ["blocked", "in-progress"], ["in-progress", "review"], ["review", "in-progress"]];

/** The word an agent writes for nobody: the pool, as a list's filter and as an assignee cleared. */
export const POOL = "pool";

/** What a task's key begins with, before its number. */
export const TASK_KEY_PREFIX = "task-";
