/**
 * What handing a task over, or copying it, would do — the board's plan
 * (`TransferPlan`, `CopyPlan`) in the words its confirm asks with, a line to
 * a sentence of its own. The plan is whole; how much of a long one is named
 * is decided here.
 */
import type { CopyPlan } from "../../ipc/generated/tasks/CopyPlan";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TransferMover } from "../../ipc/generated/tasks/TransferMover";
import type { TransferPlan } from "../../ipc/generated/tasks/TransferPlan";
import { sentence } from "../sentence";
import { POOL_LABEL, STATUS_LABEL, shownName, statusInSentence } from "./words";

/** How many tasks are named for one who holds them, and how many of those
 * who hold any: a task with twenty under it asks in a window of the same size. */
export const PLAN_KEYS_MAX = 3;
export const PLAN_HOLDERS_MAX = 4;

/** What the confirm of a transfer of `task` to `team` says. */
export function transferWords(plan: TransferPlan, task: Pick<TaskHead, "id">, team: string, person: string): string {
  const root = plan.movers.find((mover) => mover.id === task.id);
  const under = plan.movers.filter((mover) => mover.id !== task.id);
  if (root === undefined) return "";
  const leaves = plan.leavesEpic === null ? [] : [`It leaves its parent ${plan.leavesEpic} — a task and those under it stay on one team.`];
  return (under.length === 0 ? taskTransfer(root, leaves, team, person) : familyTransfer(root, under, leaves, team, person)).join("\n");
}

function taskTransfer(task: TransferMover, leaves: readonly string[], team: string, person: string): string[] {
  const stands = task.stops ? `It is ${standing(task.was)}${task.holder === null ? "" : ` with ${shownName(task.holder, person)}`} — that stops. ` : "";
  const moves = task.lands === task.was ? "stays in" : "goes back to";
  return [
    `Move ${task.id} to ${team}?`,
    ...leaves,
    `${stands}It ${moves} ${STATUS_LABEL[task.lands]}, unassigned. Its brief, comments and history go with it.`,
  ];
}

function familyTransfer(root: TransferMover, under: readonly TransferMover[], leaves: readonly string[], team: string, person: string): string[] {
  const stopped = stopLines([root, ...under].filter((mover) => mover.stops), person);
  const lands = landings(root, under);
  return [
    `Move ${root.id} and the ${tasks(under.length)} under it to ${team}?`,
    ...leaves,
    ...(stopped.length === 0 ? [] : ["Work under way stops:", ...stopped]),
    `${sentence(lands)}. All go unassigned. Briefs, comments and history go with them.`,
  ];
}

/** Whose work stops, a line for each who holds some, in the plan's order. */
function stopLines(stopped: readonly TransferMover[], person: string): string[] {
  const held = new Map<string, string[]>();
  for (const { id, holder } of stopped) {
    const name = shownName(holder ?? POOL_LABEL, person);
    held.set(name, [...(held.get(name) ?? []), id]);
  }
  const lines = [...held].map(([name, keys]) => `${name} — ${keysNamed(keys)}`);
  const rest = [...held.values()].slice(PLAN_HOLDERS_MAX);
  if (rest.length === 0) return lines;
  return [...lines.slice(0, PLAN_HOLDERS_MAX), `and ${rest.length} more — ${tasks(rest.flat().length)}`];
}

/** Where a task and those under it land: those that wait to be taken, those
 * parked, those closed. */
function landings(root: TransferMover, under: readonly TransferMover[]): string {
  const to = (lands: (status: TaskStatus) => boolean) => under.filter((mover) => lands(mover.lands));
  const queued = to((status) => status === "todo");
  const parked = to((status) => status === "backlog");
  const closed = to((status) => status !== "todo" && status !== "backlog");
  const parts: string[] = [];
  const goes = (all: readonly TransferMover[], who: string, lands: TaskStatus) => {
    const one = all.length === 1;
    const stay = all.every((mover) => mover.was === lands);
    parts.push(`${who} ${stay ? (one ? "stays in" : "stay in") : one ? "goes back to" : "go back to"} ${STATUS_LABEL[lands]}`);
  };
  // It first, with those under it that land where it does.
  const beside = root.lands === "backlog" ? parked : queued;
  goes([root, ...beside], beside.length === 0 ? "it" : `it and the ${tasks(beside.length, root.lands === "backlog" ? "parked " : "open ")} under it`, root.lands);
  if (beside !== queued && queued.length > 0) goes(queued, tasks(queued.length, "open "), "todo");
  if (beside !== parked && parked.length > 0) goes(parked, `${parked.length}`, "backlog");
  if (closed.length > 0) {
    const [{ lands }] = closed;
    const same = closed.every((mover) => mover.lands === lands);
    const stay = closed.length === 1 ? "stays" : "stay";
    parts.push(same ? `the ${closed.length} ${statusInSentence(lands)} ${stay} ${STATUS_LABEL[lands]}` : `the ${closed.length} closed ${stay} closed`);
  }
  return parts.join("; ");
}

/** What a copy is made of, as its confirm needs it. */
export interface CopySourceView {
  /** Those it waits on that still hold: the copy waits on them too. */
  openBlockers: readonly string[];
  /** How many tasks are under it: its copy has none. */
  tasks: number;
}

/** What the confirm of a copy says. */
export function copyWords(plan: CopyPlan, source: CopySourceView): string {
  const waits = source.openBlockers.length === 0 ? null : `still blocked by ${keysNamed(source.openBlockers)}`;
  const where = `its brief, priority, labels and artifacts under the same title, in ${STATUS_LABEL[plan.lands]}, unassigned`;
  const ties = [
    ...(plan.epic === null ? [] : [`under ${plan.epic}`]),
    ...(plan.leavesEpic === null ? [] : [`not under ${plan.leavesEpic}, which is closed`]),
    ...(waits === null ? [] : [waits]),
  ];
  return [
    `A new task with ${where}.`,
    ...(ties.length === 0 ? [] : [`${sentence(ties.join("; "))}.`]),
    `Without its ${source.tasks === 0 ? "" : `${tasks(source.tasks, "sub")}, `}comments or history.`,
  ].join("\n");
}

/** What a task is in, after "it is". */
const standing = (status: TaskStatus) => (status === "review" ? "in review" : statusInSentence(status));

/** `3 tasks`, `3 open tasks`. */
const tasks = (count: number, which = "") => `${count} ${which}${count === 1 ? "task" : "tasks"}`;

/** `keys`, the first few by name. */
function keysNamed(keys: readonly string[]): string {
  const more = keys.length - PLAN_KEYS_MAX;
  return `${keys.slice(0, PLAN_KEYS_MAX).join(", ")}${more > 0 ? ` +${more}` : ""}`;
}
