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

/** A task made, as its answer to `asker`, an address on its team, says where
 * it went and who is told. */
export function placedNote(task: { assignee: string | null; status: TaskStatus }, asker: string): string {
  if (task.assignee === null) return `${task.status === "backlog" ? "in the backlog, unassigned" : "in the pool"}; nobody is told`;
  return task.assignee === asker ? "assigned to you" : `assigned to ${task.assignee}; they are not told, use mail.send`;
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

/** What `kind=epic` comes to, said to an agent that sends it: a task is made
 * alike whichever kind is named, and is an epic by its subtasks. Nothing for
 * a call that does not, nor for a list that found some. */
export const EPIC_NOTE = {
  created: (kind: TaskKind | undefined) => (kind === "epic" ? "; it becomes an epic once it has subtasks" : ""),
  listed: (kind: TaskKind | null, found: number) => (kind === "epic" && found === 0 ? "kind=epic lists tasks that have subtasks" : null),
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

/** What a task made with no priority named gets. */
const USUAL_PRIORITY: TaskPriority = "normal";

/** What an agent reads of the board's tools before it calls one: each
 * tool's title and its arguments, by their names. Every agent carries all of
 * it all the time, so a text holds only what is needed before the call or
 * cannot be seen in the answer; what a refusal says is left to it. */
export function toolWords(rules: ToolRules, searchLimit: number) {
  const { caps } = rules;
  const priorities = rules.priorities.join(" | ");
  const id = "The task id (task-N)";
  const comma = "comma-separated: replaces the list, empty clears it";
  return {
    /** The filters every list-shaped answer shares. */
    filter: {
      assignee: `Only this role's; "${rules.pool}" for the unassigned`,
      priority: `Only this one: ${priorities}`,
      label: "Only with this label",
      kind: "epic: only with subtasks; task: only without",
      parent: 'Only right under this task (task-N); "none": only under no task',
    },
    create: {
      title: "Put a task on the team's board",
      args: {
        title: `What to do, in one line (≤${caps.title} characters)`,
        body: `The brief, markdown (≤${caps.body} characters); put a longer one in an artifact`,
        assignee: "A role address (impl-1); absent for the pool. Only yourself, unless you run the board",
        priority: `${rules.priorities.map((priority) => (priority === USUAL_PRIORITY ? `${priority} (default)` : priority)).join(" | ")}. Only ${USUAL_PRIORITY}, unless you run the board`,
        blockedBy: "Ids of the tasks it waits on, comma-separated",
        artifacts: "Artifact ids, comma-separated",
        labels: `At most ${caps.labels}, comma-separated: lowercase words joined by dashes, ≤${caps.label} characters each`,
        status: "todo (default) | backlog. In backlog it waits until moved to todo; its subtasks do not",
        kind: "Leave out: a task with subtasks is an epic",
        parent: "The task it goes under (task-N): any open one, a subtask too",
      },
    },
    duplicate: {
      title: "Copy a task under the same title and parent: brief, priority, labels, artifacts and open blockers, unassigned, in todo (backlog if parked). Not its comments, log or subtasks",
      args: {
        id: "The task to copy (task-N)",
      },
    },
    transfer: {
      title: "Hand an open task with all its subtasks to another team of this workspace: ids, briefs, labels and comments stay, assignees and its parent do not. For whoever runs the board; refused while a blocker ties any of them to an open task that stays",
      args: {
        id: "The task to hand over (task-N)",
        to: "The team's name or id",
      },
    },
    list: {
      title: "List the team's tasks in the statuses you name. In a row: assignee null is the pool, issuable means you can start it now, subtasks counts those right under it, more counts what task.history holds",
      args: {
        status: `Comma-separated: ${rules.statuses.join(", ")}`,
      },
    },
    search: {
      title: "Find the team's tasks, closed ones too, by words in the title, brief and comments. Best match first, with the words around it",
      args: {
        query: "The words to find; the last may be unfinished",
        status: "Only these, comma-separated",
        limit: `At most this many (${searchLimit} by default)`,
      },
    },
    get: {
      title: "Read one task: brief, comments, blockers, what it unblocks, parent, copies. issuable: you can start it now. subtasks counts those right under it; task.list parent=task-N lists them. waitingParent: the parent that holds it, and the blockers that one waits on. more counts what is left for task.history, a closed task's comments too",
      args: { id },
    },
    history: {
      title: "A task's past, one kind at a time",
      args: {
        id,
        kind: "log (default): who changed what | comments | briefs: earlier versions",
        field: "For the log: only changes of this field (status, assignee, body, …)",
        after: "For comments: only those after number n",
      },
    },
    since: {
      title: "What changed on the board since a mark: tasks as in task.list, each with changed: new, comments gained, fields moved",
      args: {
        since: "The rev of an earlier answer, or an ISO time (2026-10-06T10:00Z)",
      },
    },
    brief: {
      title: "The board at a glance, for whoever runs it: how many tasks in each open status, what waits on your decision, the labels in use, and the rev for task.since",
    },
    update: {
      title: "Change a task. Any member sets artifacts and comments; its assignee also moves it and sets labels; the rest is for whoever runs the board",
      args: {
        id,
        status: `${rules.statuses.join(" | ")}. Your own task: ${stepsWords(rules.steps)}. Starting a pool task takes it. Whoever runs the board also moves between open statuses (back in todo or backlog a task is unassigned), accepts (review → done), reopens and cancels. A task starts once its blockers and its parents' are closed, and closes once its subtasks are. Starting it starts its parents too`,
        assignee: `A role address, or "${rules.pool}"`,
        priority: priorities,
        title: "A new title",
        body: "A new brief",
        blockedBy: `Ids of all the tasks it waits on, ${comma}`,
        artifacts: `Artifact ids, ${comma}`,
        labels: `Labels, ${comma}`,
        parent: 'The task it goes under (task-N): any open one; "none" for no parent. Applied before status',
        comment: `A comment to add with the change (≤${caps.comment} characters)`,
      },
    },
    comment: {
      title: "Add a comment to a task",
      args: {
        id,
        body: `The comment (≤${caps.comment} characters)`,
      },
    },
  };
}

/** The assignee's steps, read off the board's own table, so the words cannot
 * drift from the moves it allows: a pair that goes both ways is said once,
 * where the first of the two stands. */
function stepsWords(steps: ToolRules["steps"]): string {
  const back = ([from, to]: ToolRules["steps"][number]) => steps.findIndex(([start, end]) => start === to && end === from);
  return steps
    .flatMap((step, at) => {
      const other = back(step);
      return other !== -1 && other < at ? [] : [step.join(other === -1 ? " → " : " ↔ ")];
    })
    .join(", ");
}

/** The statuses of finished work. */
const closedOf = ({ statuses, open }: Pick<ToolRules, "statuses" | "open">) => statuses.filter((status) => !open.includes(status)).join(", ");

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
