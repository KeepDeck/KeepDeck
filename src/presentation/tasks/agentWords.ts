/**
 * The words the board's commands say to an agent: what each tool is and
 * takes, what is wrong with an argument, and beside a write's answer where a
 * task landed and who is told — the board tells nobody — what a copy left at
 * its default, and a write not saved yet. One home, so every command says
 * them the same.
 */
import { listed } from "../../domain/listed";
import type { NotCarried } from "../../ipc/generated/tasks/NotCarried";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";

/** A task made, or handed over, as its answer says where it went. */
export function placedNote(task: { id: string; assignee: string | null }): string {
  return task.assignee === null
    ? "in the team's pool — anyone on the team may take it; nobody is told by the board"
    : `assigned to ${task.assignee} — the board tells nobody; you can tell them with mail.send, naming ${task.id}`;
}

/** A copy made: what it was copied from, where it waits, and what it left
 * at its default. */
export function copiedNote(source: string, parked: boolean, left: readonly NotCarried[]): string {
  const where = parked ? "parked in the team's backlog" : "in the team's pool";
  const notCarried = notCarriedText(left);
  return `copied from ${source}, ${where}` + (notCarried ? `; ${notCarried}` : "");
}

/** A task handed to another team: on their board, unassigned, and nobody
 * told — not the members there who run that board, nor whoever held it.
 * The asker was never briefed on that team, so they are named by the
 * addresses it writes to them at, `runners`, as the mail's grammar spells
 * them. */
export function handedNote(team: string, id: string, heldBy: string | null, runners: readonly string[]): string {
  const tell = runners.length > 0 ? `tell ${listed(runners, "or")} with mail.send` : `nobody on ${team} runs it right now, so tell your user`;
  return (
    `on ${team}'s board now, unassigned — the board tells nobody; ${tell}, naming ${id}` +
    (heldBy !== null ? `, and ${heldBy}, who held it` : "")
  );
}

/** The one sentence a caller hears when its change is held but not yet on
 * disk, and why; empty when it landed. Whether the board tries it again
 * is the board's word. */
export function unsavedNote(saved: boolean, reason: string | null, retrying: boolean): string {
  if (saved) return "";
  return ` — NOT saved to disk yet (${reason ?? "unknown"}); the board keeps it in memory` + (retrying ? " and retries" : ", and nothing tries it again");
}

/** What a copy left at its default, said to the agent that asked for it
 * (task.duplicate), or null when it carried everything. */
export function notCarriedText(left: readonly NotCarried[]): string | null {
  if (left.length === 0) return null;
  const said = left.map((item) => {
    switch (item.field) {
      case "priority":
        return `priority (${item.was}) — yours to set at creation is normal`;
      case "labels":
        return `labels (${item.was}) — a pool task's are set by whoever runs the team's board`;
      case "parent":
        return `the parent ${item.was} — it is closed, and open work goes under no closed task`;
    }
  });
  return `not carried over: ${said.join("; ")}`;
}

/** What `kind=epic` means now, said to an agent that still sends it: its
 * prompt is of before a task could go under any other. Nothing for a call
 * that does not. */
export const EPIC_NOTE = {
  created: (kind: TaskKind | undefined) => (kind === "epic" ? "; made as a plain task: there are no epics any more — name it as the parent of others, and they are its subtasks" : ""),
  listed: (kind: TaskKind | null) => (kind === "epic" ? "kind=epic lists the tasks with subtasks now — one made as an epic is here once it has any" : null),
} as const;

/** What the board's own rules put into the texts: its tables, written by
 * the machine and handed in, so no text can say another rule. */
export interface ToolRules {
  /** Every status, in ladder order. */
  statuses: readonly TaskStatus[];
  /** Those of work not finished. */
  open: readonly TaskStatus[];
  /** Highest first. */
  priorities: readonly TaskPriority[];
  /** How much a field holds: a text in characters, the labels in number,
   * each label in characters. */
  caps: { title: number; body: number; comment: number; labels: number; label: number };
  /** The assignee's own steps. */
  steps: readonly (readonly [TaskStatus, TaskStatus])[];
  /** The word for nobody. */
  pool: string;
}

const MORE_NOTE = "`more` counts what is left for task.history: comments, the change log, earlier briefs";

/** What an agent reads of the board's tools before it calls one: each
 * tool's title and its arguments, by their names. */
export function toolWords(rules: ToolRules, searchLimit: number) {
  const { caps } = rules;
  const priorities = rules.priorities.join(" | ");
  return {
    /** The filters every list-shaped answer shares. */
    filter: {
      assignee: `Only this role's tasks; "${rules.pool}" for the unassigned`,
      priority: `Only tasks of this priority: ${priorities}`,
      label: "Only tasks carrying this label",
      kind: "epic — only tasks with subtasks; task — only those with none",
      parent: "Only the tasks right under this one (task-N); \"none\" for those under no other",
    },
    create: {
      title: "Put a task on the team's board",
      args: {
        title: `What to do, in one line (≤${caps.title} characters)`,
        body: `The brief, markdown (≤${caps.body} characters); a long one belongs in an artifact named under artifacts`,
        assignee: "A role address on the team (impl-1); \"none\" or absent for the pool. Unless your role runs the team's board, only yourself",
        priority: `${priorities} — normal by default; unless your role runs the team's board, normal`,
        blockedBy: "Task ids this one waits on, comma-separated — same board only",
        artifacts: "Artifact ids to attach, comma-separated",
        labels: `Labels, comma-separated — at most ${caps.labels} words (lowercase, dashes between, ≤${caps.label} characters); "Copy Edit" is kept as copy-edit`,
        status: "todo (default) | backlog — backlog parks it: on the board, not to be started until whoever runs the team's board moves it to todo",
        kind: "Leave it out: every task is made alike, and any may get subtasks. \"epic\" is still accepted and makes a plain task",
        parent: "The task to make it under (task-N), \"none\" or absent for none: any open task of the team, a subtask too. The parent closes only after this task, and this task starts only while no parent over it is blocked or waits on a task still open. Give the parent an assignee if somebody is to finish it: once work under it starts it leaves todo, and can no longer be taken from the pool",
      },
    },
    duplicate: {
      title: "Copy a task as a fresh one under the SAME title: its brief, priority, labels, artifacts and the blockers still open, in todo (the backlog if it is parked), held by no one — not its comments, log or assignee. The copy stays under the same parent while that one is open; the tasks under the source are not copied. The copy is linked to its source (task.get: copiedFrom on the copy, copies on the source), and both logs say so",
      args: {
        id: "The task to copy (task-N)",
      },
    },
    transfer: {
      title: "Hand a task to another team of this workspace: the same task (id, brief, labels, comments and log kept) on their board, unassigned, back in todo (the backlog if it is parked). Every task under it goes with it, at any depth (closed ones stay closed), and it leaves the parent it was under. Yours to do if your role runs the team's board; refused for a closed task, or one still linked by blockers to your team",
      args: {
        id: "The task to hand over (task-N)",
        to: "The team to hand it to — its name or id, in this workspace",
      },
    },
    list: {
      title: `List the team's tasks in the statuses you name — per task: id, title, status, priority, assignee (null = pool), author, blockedBy, labels, issuable (you can start it now: in todo with every blocker done or cancelled, no parent over it waiting, and yours or the pool's — anyone's if you run the board), artifacts (count), updated; a task with subtasks adds subtasks (how many right under it are done, open, cancelled), a task under another adds parent; parent=task-N lists the subtasks of one. ${MORE_NOTE}. Closed work (${closedOf(rules)}) only when you name it; task.search finds a task by its words`,
      args: {
        status: `One or several statuses, comma-separated: ${rules.statuses.join(", ")}`,
      },
    },
    search: {
      title: `Find the team's tasks by their words — title, brief and comments, closed work included — best match first, each with where it matched (its brief, or comment n) and the words around it. ${MORE_NOTE}`,
      args: {
        query: "The words to find; a word being typed matches as a prefix",
        status: "Only these statuses, comma-separated",
        limit: `At most this many hits (${searchLimit} by default)`,
      },
    },
    get: {
      title: `Read one task as it stands: its brief whole, its thread while it is open, blockers with their statuses, what it unblocks, issuable (you can start it now), parent (the task it is under, or null), copiedFrom (the key it was copied from, "gone" if that task left the board, null if it is no copy) and copies. A task with subtasks adds subtasks (how many right under it are done, open, cancelled); they themselves come from task.list parent=task-N status=…, by the statuses you want, and a change of one is its own in task.since, not its parent's. A task held by a parent adds waitingParent: the nearest one over it that waits, and the open blockers it waits on — none when it only stands in blocked. ${MORE_NOTE} — a closed task's comments are there too`,
      args: {
        id: "The task id (task-N)",
      },
    },
    history: {
      title: "A task's past, one kind at a time: its change log (who moved what, when — a brief edit names the versions), its comments, or its earlier briefs (each version's text)",
      args: {
        id: "The task id (task-N)",
        kind: "log (default) | comments | briefs",
        field: "For the log: only changes of this field (status, assignee, body, …)",
        after: "For the comments: only those after this one, by its number n — what you have read already stays out",
      },
    },
    since: {
      title: `What changed on the team's board since a mark: the tasks touched since then, as task.list rows, each with what changed — changed.new (made since), changed.comments (how many it gained), changed.fields (what its log says moved). The mark is a rev — every task answer carries the board's, exact — or a time (ISO 8601, "2026-10-06T10:00Z" — the updated of any answer is one), which counts a task changed at that moment as changed. ${MORE_NOTE}`,
      args: {
        since: "A rev from an earlier answer, or an ISO time",
      },
    },
    brief: {
      title: "For whoever runs the team's board: the board at a glance — how many tasks stand in each open status, what waits on your decision (tasks in review to accept or send back, tasks blocked), and the labels its tasks carry, the most used first, each with how many carry it, closed work included; with the board's rev for task.since",
    },
    update: {
      title: "Change a task: move it along, reassign it, edit its fields. Any member adds artifacts and comments; an assignee also moves its own task and sets its labels; the rest is for whoever runs the team's board",
      args: {
        id: "The task id (task-N)",
        status: statusArg(rules),
        assignee: `A role address on the team; "${rules.pool}" or "none" to unassign`,
        priority: priorities,
        title: "A new title",
        body: "A new brief",
        blockedBy: "Task ids this one waits on, comma-separated; empty string for none",
        artifacts: "Artifact ids attached, comma-separated; empty string for none",
        labels: "The task's labels, comma-separated, replacing the set; empty string for none",
        parent: "The task it is under (task-N), \"none\" for none: any open task of the team but itself and those under it. Applied before status: to close a task and put it under a closed one, close it first in its own call",
        comment: `A comment for its thread, added with the rest of the call or not at all (≤${caps.comment} characters)`,
      },
    },
    comment: {
      title: "Add to a task's thread — it stays with the task",
      args: {
        id: "The task id (task-N)",
        body: `The comment (≤${caps.comment} characters)`,
      },
    },
  };
}

/** The statuses of finished work. */
const closedOf = ({ statuses, open }: Pick<ToolRules, "statuses" | "open">) => statuses.filter((status) => !open.includes(status)).join(", ");

/** task.update's status: the assignee's steps are read off the board's own
 * table, so the words cannot drift from the moves the board allows. */
const statusArg = (rules: ToolRules) =>
  `${rules.statuses.join(" | ")}. Your own task: ${rules.steps.map(([from, to]) => `${from} → ${to}`).join(", ")}. A pool task is taken by whoever starts it. Whoever runs the team's board also moves a task between any open statuses — work sent back to todo or backlog goes back to the pool — accepts it (review → done), reopens a closed one into todo or backlog, and cancels. Entering work from the queue or a block, and accepting it, wait for every blocker to be done or cancelled; entering it waits for the parents above too: none may be blocked or have an open blocker. A task is done or cancelled only once every task under it is closed, one under a closed parent reopens only after the parent, and a parent begun goes back to todo or backlog only once nothing under it is under way — for everyone. A task in in-progress, review or done, moved there or put under a new parent, itself or with one it is under, moves every parent over it still in todo or backlog to in-progress; the answer does not name them, and blocked alone moves none. A refused move says where the task can go from where it is`;

/** More values than this are a list to choose from, not a choice. */
const SAID_AS_A_CHOICE = 3;

/** An argument that is not what its command takes, said to the agent that
 * sent it. */
export const BAD_ARGUMENT = {
  notAnAgent: "only an agent pane can use the task board — this connection is not attached to one",
  notOneOf: (name: string, values: readonly string[], sent: string) => `${name} must be ${values.length > SAID_AS_A_CHOICE ? `one of ${values.join(", ")}` : listed(values, "or")}, not "${sent}"`,
  /** A blank in a change: whether it was meant is not known, and what the task
   * has would be lost by it. */
  blankChange: {
    assignee: (pool: string) => `assignee is empty — name a role, or "${pool}" to unassign`,
    body: () => "body is empty — give the new brief whole, or leave the argument out to keep the one it has",
    parent: () => 'parent is empty — name a task, or "none" to take this one out from under its parent',
  },
  notATaskId: (sent: string) => `"${sent}" is not a task id — ids look like task-N`,
  noStatuses: (rules: Pick<ToolRules, "statuses" | "open">) => `name the statuses you want — one or several of ${rules.statuses.join(", ")} (closed work is ${closedOf(rules)})`,
  noQuery: "say what to find",
  notAPast: (kinds: readonly string[], sent: string) => `kind must be ${kinds.join(", ")}, not "${sent}"`,
  /** An argument of one part of a past, sent with another. */
  ofAnotherPast: (name: string, its: string, kind: string) => `${name} is for kind=${its}, not for ${kind}`,
  notACommentNumber: (sent: number) => `after must be a comment's number, not ${sent}`,
  notAMark: (sent: string) => `"${sent}" is neither a rev nor a time — give a rev from an earlier answer, or an ISO time`,
  nothingToChange: "nothing to change — pass at least one of status, assignee, priority, title, body, blockedBy, artifacts, labels, parent, comment",
} as const;
