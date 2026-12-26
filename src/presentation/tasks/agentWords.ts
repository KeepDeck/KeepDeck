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
export function placedNote(task: { teamId: string | null; assignee: string | null; status: TaskStatus }, asker: string): string {
  if (task.teamId === null) return "no team assigned. A board manager can take it with task.transfer using their own teamId and expectedAssignmentV. Use mail.send to suggest it";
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
        return `labels (${item.was}) — only those who manage tasks can set them in the pool`;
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
  const destination = 'Use "project" for no team or an exact team ID from workspace.list in this project';
  const comma = "comma-separated: replaces the list, empty clears it";
  return {
    expectedAssignmentV: "Pass assignmentV from the task you read, including 0. Read it again if the assignment changed",
    parentAssignmentV: "Pass assignmentV from the new parent when setting parent. Omit only at version 0",
    scope: "team (default) for your queue or project for all teams and tasks without a team",
    /** The filters every list-shaped answer shares. */
    filter: {
      assignee: `A role on your own team, or "${rules.pool}" for tasks without a role`,
      priority: `Only this one: ${priorities}`,
      label: "Only with this label",
      kind: "epic: only with subtasks; task: only without",
      parent: 'Only right under this task (task-N); "none": only under no task',
    },
    create: {
      title: "Create a project task for your team by default",
      args: {
        title: `What to do, in one line (≤${caps.title} characters)`,
        body: `The brief, markdown (≤${caps.body} characters); put a longer one in an artifact`,
        to: `${destination}. Defaults to your team. Other destinations require board management rights and no assignee`,
        assignment: 'Legacy "none" means to=project. Omit both to and assignee when using it',
        assignee: "A role on your own team (impl-1). Omit for the team pool. Only yourself unless you manage tasks",
        priority: `${rules.priorities.map((priority) => (priority === USUAL_PRIORITY ? `${priority} (default)` : priority)).join(" | ")}. Only ${USUAL_PRIORITY}, unless you run the board`,
        blockedBy: "Ids of the tasks it waits on, comma-separated",
        blocks: "An existing task (task-N) that must wait for this one. Creation and linking succeed or fail together",
        blocksAssignmentV: "Pass assignmentV from the task named in blocks. Omit only at version 0",
        artifacts: "Artifact ids, comma-separated",
        labels: `At most ${caps.labels}, comma-separated: lowercase words joined by dashes, ≤${caps.label} characters each`,
        status: "todo (default) | backlog. In backlog it waits until moved to todo; its subtasks do not",
        kind: "Leave out: a task with subtasks is an epic",
        parent: "An open task (task-N) you can add subtasks to",
      },
    },
    duplicate: {
      title: "Copy a task under the same title and parent: brief, priority, labels, artifacts and open blockers, unassigned, in todo (backlog if parked). Not its comments, log or subtasks",
      args: {
        id: "The task to copy (task-N)",
      },
    },
    transfer: {
      title: "Board managers can transfer one open task from their team or take a task without a team. Clears the role and keeps status, links and history. Notify the receiving team with mail.send",
      args: {
        id,
        to: `${destination}. If teamId is null, use only your own team ID`,
      },
    },
    list: {
      title: "List tasks by status. A null teamId means no team. With a team, a null assignee means the team pool. issuable means you can start it now",
      args: {
        status: `Comma-separated: ${rules.statuses.join(", ")}`,
      },
    },
    search: {
      title: "Search the whole project, including closed tasks, by words in the title, brief and comments. Best match first, with the words around it",
      args: {
        query: "The words to find; the last may be unfinished",
        status: "Only these, comma-separated",
        limit: `At most this many (${searchLimit} by default)`,
      },
    },
    get: {
      title: "Read a project task with its brief, comments, blockers, parent and copies. task.list scope=project parent=task-N lists its direct subtasks by status. waitingParent shows what holds it up. more counts entries available through task.history",
      args: { id },
    },
    history: {
      title: "Read the history of any task in this project",
      args: {
        id,
        kind: "log (default): who changed what | comments | briefs: earlier versions",
        field: "Limit the log to one field (team, status, assignee, body, …)",
        after: "For comments: only those after number n",
      },
    },
    since: {
      title: "List changes since a mark, including team transitions in order for each task. Tasks that left your team appear here too",
      args: {
        since: "Use the cursor from task.list or task.since for the same project and scope. A rev or ISO time (2026-10-06T10:00Z) also works",
      },
    },
    brief: {
      title: "Summarize your team's open tasks, pending decisions and labels. Requires board management rights",
    },
    update: {
      title: "Change a task on your team. Members can attach artifacts and comment. Assignees can also move their tasks and set labels. Other changes require board management rights",
      args: {
        id,
        status: `${rules.statuses.join(" | ")}. Your own task: ${stepsWords(rules.steps)}. Starting a pool task takes it. Whoever runs the board also moves between open statuses (back in todo or backlog a task is unassigned), accepts (review → done), reopens and cancels. A task starts once its blockers and its parents' are closed, and closes once its subtasks are. Starting it starts its parents too`,
        assignee: `A role on your team, or "${rules.pool}" to remove just the role`,
        priority: priorities,
        title: "A new title",
        body: "A new brief",
        blockedBy: `Ids of all the tasks it waits on, ${comma}. Also pass expectedBlockers`,
        expectedBlockers: 'When replacing blockedBy, pass its original ids, comma-separated. Use "" if it was empty',
        artifacts: `Artifact ids, ${comma}`,
        labels: `Labels, ${comma}`,
        parent: 'New parent (task-N) or "none" to detach. Also pass expectedParent',
        expectedParent: 'Current parent (task-N) or "none" if there is no parent',
        oldParentAssignmentV: "Pass assignmentV from the current parent when moving or detaching a task. Omit only at version 0",
        comment: `A comment to add with the change (≤${caps.comment} characters)`,
      },
    },
    comment: {
      title: "Add a comment to a task on your team",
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
  blankDestination: 'to must be "project" or a team ID from workspace.list',
  twoDestinations: "use to or assignment, never both",
  conflictingAssignment: 'omit assignee when using to=project or assignment="none"',
  badVersion: (name: string) => `${name} must be the unsigned 32-bit assignmentV from the task you read`,
  badExpectedParent: 'expectedParent must be a task id (task-N) or "none"',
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
  notAMark: (sent: string) => `"${sent}" is invalid. Pass a cursor from task.list or task.since, a rev or an ISO time`,
  nothingToChange: "nothing to change — pass at least one of status, assignee, priority, title, body, blockedBy, artifacts, labels, parent, comment",
} as const;
