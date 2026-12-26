import { present } from "@keepdeck/plugin-api/testing";
import type { TaskFacts } from "../../ipc/generated/tasks/TaskFacts";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { HeldBoard } from "./boardView";
import { LAST_LIFE, heldAt } from "./published.test-support";

const published = heldAt(LAST_LIFE.life, LAST_LIFE.version);
/** A task and an epic as the board publishes them, to be told apart by key. */
const work = present(published.snapshot.tasks.find((task) => task.head.id === "task-2"), "a task");
export const epic = present(published.snapshot.tasks.find((task) => task.head.id === "task-1"), "an epic");

/** `from` as task `n`: tied to nothing but what `facts` say. */
export const as = (from: TaskView, n: number, status: TaskStatus, facts: Partial<TaskFacts> = {}, head: Partial<TaskHead> = {}): TaskView => ({
  head: { ...from.head, uid: `uid-${n}`, id: `task-${n}`, title: `Title ${n}`, status, priority: "normal", assignee: null, ...head },
  facts: { ...from.facts, epic: null, blockedBy: [], openBlockers: [], waitingParent: null, unblocks: [], issuable: false, ...facts },
});
export const task = (n: number, status: TaskStatus = "todo", facts: Partial<TaskFacts> = {}, head: Partial<TaskHead> = {}) => as(work, n, status, facts, head);
/** A board of `tasks`, handed out in their order. */
export const boardOf = (...tasks: TaskView[]): HeldBoard => ({
  ...published.board,
  tasks: Object.fromEntries(tasks.map((one) => [one.head.uid, one])),
  queue: tasks.map((one) => one.head.id),
});
