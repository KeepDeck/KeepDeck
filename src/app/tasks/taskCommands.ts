/**
 * The task commands — `task.create`, `task.duplicate`, `task.transfer`,
 * `task.list`, `task.search`, `task.get`, `task.history`, `task.since`,
 * `task.brief`, `task.update`, `task.comment` — what an agent uses to put
 * work on its team's board and read it back, and therefore the MCP tools
 * it sees for it.
 *
 * What an answer costs follows the work in flight and what changed, never
 * the board's age (task-221): a list names the statuses it wants, closed
 * work is read only when asked for, a task's history is its own command,
 * and every answer carries counts (`more`) of what it left for another
 * call — the agent sees it is there, and fetches it when it needs it.
 *
 * Registered while the Tasks toggle is on and the board is claimed, so a
 * tool exists only when a call can succeed. Every command reads WHO IS
 * CALLING and refuses anyone it cannot place on a team: the caller's team
 * is the board it may read and write, and nothing else.
 *
 * The board's machine decides every call: each command reads the caller's
 * arguments, asks the machine through its door — a read, a search or an
 * intent — and lays its answer out as agents read it (`agentAnswerView`).
 * What it refuses, and why, is the machine's; the words are presentation's.
 *
 * Answers are FACTS about the board. The one sentence that offers a next
 * step — telling the assignee by mail — offers; it does not oblige. The
 * board delivers nothing to anyone.
 */
import {
  resolveTeamRef,
  type CommandArgs,
  type CommandRegistry,
  type CommandSource,
  type CommandSpec,
} from "../../domain/commands";
import { type Team, type Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import { formatAddress, holdersOf, seatsOnTeam, senderOf } from "../../domain/mail";
import { isNotRead } from "../../ipc/tasks";
import type { BoardAsker } from "../../ipc/generated/shell/BoardAsker";
import type { AgentAnswer } from "../../ipc/generated/tasks/AgentAnswer";
import type { AgentRead } from "../../ipc/generated/tasks/AgentRead";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Filters } from "../../ipc/generated/tasks/Filters";
import type { Hit } from "../../ipc/generated/tasks/Hit";
import type { Mark } from "../../ipc/generated/tasks/Mark";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { Task } from "../../ipc/generated/tasks/Task";
import type { TaskChange } from "../../ipc/generated/tasks/TaskChange";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskSearch } from "../../ipc/generated/tasks/TaskSearch";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { POOL, TASK_KINDS, TASK_PRIORITIES, TASK_STATUSES, WORKER_STEPS } from "../../ipc/generated/tasks/ladder";
import { parseInstant } from "@keepdeck/plugin-api";
import {
  answered,
  briefAnswer,
  changedAnswer,
  commentedAnswer,
  copiedAnswer,
  createdAnswer,
  fullAnswer,
  handedAnswer,
  hitsAnswer,
  listAnswer,
  pastAnswer,
  savedOf,
  sinceAnswer,
} from "../../presentation/tasks/agentAnswerView";
import { notAppliedWords, notReadWords } from "../../presentation/tasks/refusalWords";
import { mintTaskUid } from "../ids";
import { agentCaller } from "./boardCaller";
import { isOneOf } from "../../domain/json";

/** The boards' doors an agent's call goes through. */
export interface AgentDoors {
  /** A read of `team`'s board — the caller's own for null; refused with a
   * `NotRead`. */
  read(source: WriteSource, asker: BoardAsker, team: string | null, read: AgentRead): Promise<Answered<AgentAnswer>>;
  /** A search of `team`'s tasks — the caller's own for null; refused with
   * a `NotRead`. */
  find(source: WriteSource, asker: BoardAsker, team: string | null, search: TaskSearch): Promise<Answered<Hit[]>>;
  /** An intent, decided by the board of `source`'s workspace. */
  intent(source: WriteSource, asker: BoardAsker, roster: string[], op: Op): Promise<Asked>;
}

export interface TaskCommandDeps {
  /** The deck as it stands, as workspaces and nothing else. */
  workspaces(): readonly Workspace[];
  doors: AgentDoors;
}

const NOT_AN_AGENT =
  "only an agent pane can use the task board — this connection is not attached to one";

/** Who is calling, placed on the deck: its workspace, its team, and how it
 * asks its board. */
interface Caller {
  workspace: Workspace;
  team: Team;
  source: WriteSource;
  asker: BoardAsker;
  roster: string[];
}

function caller(source: CommandSource, deps: TaskCommandDeps): Caller {
  const sender = senderOf(source);
  if (!sender) throw new Error(NOT_AN_AGENT);
  const placed = agentCaller(deps.workspaces(), sender.paneId);
  if (!placed) throw new Error(NOT_AN_AGENT);
  return { workspace: placed.workspace, team: placed.team, source: placed.source, asker: placed.asker, roster: placed.roster };
}

/** The team a call names — by its name or id, in the caller's workspace —
 * or null when it names none. Whose board the caller may read and write is
 * the board's to judge (it refuses another team's), not this reading's. */
function namedTeam(args: CommandArgs, who: Caller): Team | null {
  const named = str(args, "team");
  if (named === undefined) return null;
  const resolved = resolveTeamRef(who.workspace, named);
  if (!resolved.ok) throw new Error(resolved.message);
  return resolved.value;
}

function str(args: CommandArgs, name: string): string | undefined {
  const value = args[name];
  return typeof value === "string" && value.trim() ? value.trim() : undefined;
}

/** A comma-separated list of ids, as every array argument travels. */
function ids(args: CommandArgs, name: string): string[] | undefined {
  const value = args[name];
  if (typeof value !== "string") return undefined;
  return value
    .split(",")
    .map((id) => id.trim())
    .filter((id) => id !== "");
}

/** `words` as one choice among them: "high, normal or low". */
const anyOf = (words: readonly string[]) => (words.length < 2 ? words.join("") : `${words.slice(0, -1).join(", ")} or ${words[words.length - 1]}`);

function priorityArg(args: CommandArgs): TaskPriority | undefined {
  const value = str(args, "priority");
  if (value === undefined) return undefined;
  if (!isOneOf(TASK_PRIORITIES, value)) throw new Error(`priority must be ${anyOf(TASK_PRIORITIES)}, not "${value}"`);
  return value;
}

/** Whether an argument is a status word, as the ladder spells it. */
const isTaskStatus = (value: string): value is TaskStatus => isOneOf(TASK_STATUSES, value);

function statusArg(args: CommandArgs): TaskStatus | undefined {
  const value = str(args, "status");
  if (value === undefined) return undefined;
  if (!isTaskStatus(value)) {
    throw new Error(`status must be one of ${TASK_STATUSES.join(", ")}, not "${value}"`);
  }
  return value;
}

function kindArg(args: CommandArgs): TaskKind | undefined {
  const value = str(args, "kind");
  if (value === undefined) return undefined;
  if (!isOneOf(TASK_KINDS, value)) throw new Error(`kind must be ${anyOf(TASK_KINDS)}, not "${value}"`);
  return value;
}

/** The epic an argument names — a key, or null for none ("none"); absent
 * when not given. The one reading of the word, for every command. */
function parentArg(args: CommandArgs): string | null | undefined {
  const value = str(args, "parent");
  if (value === undefined) return undefined;
  return value === "none" ? null : value;
}

/** A task's key as an argument spells it: `task-N`. Read as the call's
 * argument, so a call that passed a role or prose is told what it did. */
function taskIdArg(args: CommandArgs): string {
  const value = str(args, "id") ?? "";
  if (!/^task-\d+$/.test(value)) throw new Error(`"${value}" is not a task id — ids look like task-N`);
  return value;
}

/** A read of the board of the team the call names — the caller's own when
 * it names none; what the board would not read, said in its words. */
async function read(deps: TaskCommandDeps, who: Caller, args: CommandArgs, query: AgentRead): Promise<Answered<AgentAnswer>> {
  try {
    return await deps.doors.read(who.source, who.asker, namedTeam(args, who)?.id ?? null, query);
  } catch (refused: unknown) {
    if (isNotRead(refused)) throw new Error(notReadWords(refused));
    throw refused;
  }
}

/** The read's answer of kind `kind` — the only kind its read is answered
 * with. */
function answerOf<K extends AgentAnswer["kind"]>(answered: Answered<AgentAnswer>, kind: K): Extract<AgentAnswer, { kind: K }> {
  const answer = answered.answer;
  if (!isAnswerOf(answer, kind)) throw new Error(`the board answered a ${kind} read with a ${answer.kind}`);
  return answer;
}

const isAnswerOf = <K extends AgentAnswer["kind"]>(answer: AgentAnswer, kind: K): answer is Extract<AgentAnswer, { kind: K }> =>
  answer.kind === kind;

type Applied = Extract<Asked, { kind: "applied" }>;

/** An intent asked as the caller; refused, or not decided, said in words. */
async function intend(deps: TaskCommandDeps, who: Caller, op: Op): Promise<Applied> {
  const asked = await deps.doors.intent(who.source, who.asker, who.roster, op);
  if (asked.kind !== "applied") throw new Error(notAppliedWords(asked));
  return asked;
}

/** The task an applied intent touched first — the one it was about. */
function touched(applied: Applied): { task: Task; changed: Applied["tasks"][number]["changed"]; heldBy: string | null } {
  const first = applied.tasks[0];
  if (!first) throw new Error("the board applied the intent and named no task");
  return first;
}

/** A write's being saved, as the board answered it. */
const savedFrom = (applied: Applied) => savedOf(applied.unsaved, applied.retrying);

const TEAM_ARG = {
  name: "team",
  type: "string",
  description: "The team whose board this is about — your own by default, and only your own",
} as const;

function createCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.create",
    title: "Put a task on the team's board",
    args: [
      { name: "title", type: "string", required: true, description: "What to do, in one line (≤120 characters)" },
      { name: "body", type: "string", description: "The brief, markdown (≤8 KiB); a long one belongs in an artifact named under artifacts" },
      { name: "assignee", type: "string", description: "A role address on the team (impl-1); omit for the pool. Unless your role runs the team's board, only yourself" },
      { name: "priority", type: "string", description: "high | normal | low — normal by default; unless your role runs the team's board, normal" },
      { name: "blockedBy", type: "string", description: "Task ids this one waits on, comma-separated — same board only" },
      { name: "artifacts", type: "string", description: "Artifact ids to attach, comma-separated" },
      { name: "labels", type: "string", description: "Labels, comma-separated — at most 5 words (lowercase, dashes between, ≤24 characters); \"Copy Edit\" is kept as copy-edit" },
      { name: "status", type: "string", description: "todo (default) | backlog — backlog parks it: on the board, never issuable, until whoever runs the team's board moves it to todo" },
      { name: "kind", type: "string", description: "task (default) | epic — an epic groups tasks under it, one level deep; it walks the statuses as any task does, and closes only once every task under it is closed" },
      { name: "parent", type: "string", description: "The epic to make it under (task-N), \"none\" or absent for none: an open epic of the team; a task, not an epic, goes under one" },
      TEAM_ARG,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const parent = parentArg(args);
      // Where it may start, and on which team — the caller's own when it
      // names none — is the board's to judge.
      const applied = await intend(deps, who, {
        kind: "create",
        task: {
          teamId: namedTeam(args, who)?.id,
          title: str(args, "title") ?? "",
          body: typeof args.body === "string" ? args.body : undefined,
          assignee: str(args, "assignee") ?? null,
          priority: priorityArg(args),
          blockedBy: ids(args, "blockedBy"),
          artifacts: ids(args, "artifacts"),
          labels: ids(args, "labels"),
          status: str(args, "status"),
          kind: kindArg(args),
          parent: parent ?? undefined,
        },
        uid: mintTaskUid(),
      });
      // The board delivers nothing. Said once, as an offer — the assignee
      // learns of the task only if somebody tells them.
      return createdAnswer(touched(applied).task, parent ?? null, savedFrom(applied), applied.storeRev);
    },
  };
}

function duplicateCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.duplicate",
    title:
      "Copy a task as a fresh one under the SAME title: its brief, priority, labels, artifacts and the blockers still open, in todo (the backlog if it is parked), held by no one — not its comments, log or assignee. A copy of work stays under its epic while the epic is open; a copy of an epic is an epic with no tasks. The copy is linked to its source (task.get: copiedFrom on the copy, copies on the source), and both logs say so",
    // No team to name: a copy is made on its source's board, and whose that
    // board may be copied from is the board's to judge.
    args: [{ name: "id", type: "string", required: true, description: "The task to copy (task-N)" }],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      const applied = await intend(deps, who, { kind: "duplicate", id, uid: mintTaskUid() });
      // What the create's rules left out is the board's answer, said here.
      return copiedAnswer(touched(applied).task, id, applied.notCarried, savedFrom(applied), applied.storeRev);
    },
  };
}

function transferCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.transfer",
    title:
      "Hand a task to another team of this workspace: the same task (id, brief, labels, comments and log kept) on their board, unassigned, back in todo (the backlog if it is parked). An epic goes with every task under it (closed ones stay closed); a task handed over alone leaves its epic. Yours to do if your role runs the team's board; refused for a closed task, or one still linked by blockers to your team",
    // No team to name: a task is handed over from its own team's board, the
    // caller's, which the board holds it to.
    args: [
      { name: "id", type: "string", required: true, description: "The task to hand over (task-N)" },
      { name: "to", type: "string", required: true, description: "The team to hand it to — its name or id, in this workspace" },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      // The team a hand-over leaves, by its name as the deck has it: the
      // caller's own, whose board the task is on.
      const team = who.team;
      const id = taskIdArg(args);
      const target = resolveTeamRef(who.workspace, str(args, "to") ?? "");
      if (!target.ok) throw new Error(target.message);
      const applied = await intend(deps, who, {
        kind: "transfer",
        id,
        teams: { from: { id: team.id, name: team.name }, to: { id: target.value.id, name: target.value.name } },
      });
      const moved = touched(applied);
      // The board delivers nothing — the new team hears of it only if told,
      // nor does whoever held it — so the answer names who runs that board.
      // Addressed from outside that team, as the mail's grammar spells it:
      // by the team's id, which a rename does not move.
      const runners = holdersOf(seatsOnTeam(who.workspace, target.value.id), "manageBoard").map((runner) => formatAddress(runner, target.value));
      return handedAnswer(moved.task, target.value.name, moved.heldBy, runners, savedFrom(applied), applied.storeRev);
    },
  };
}

/** The statuses a call names, one or several ("todo,in-progress") — every
 * one a status there is. */
function statusesArg(args: CommandArgs, required: boolean): TaskStatus[] | undefined {
  const named = ids(args, "status");
  if (named === undefined || named.length === 0) {
    if (required) throw new Error(`name the statuses you want — one or several of ${TASK_STATUSES.join(", ")} (closed work is done, cancelled)`);
    return undefined;
  }
  const statuses: TaskStatus[] = [];
  for (const status of named) {
    if (!isTaskStatus(status)) throw new Error(`status must be one of ${TASK_STATUSES.join(", ")}, not "${status}"`);
    statuses.push(status);
  }
  return statuses;
}

/** The filters every list-shaped answer shares, as the call names them. */
function filtersOf(args: CommandArgs, statuses: readonly TaskStatus[] | undefined): Filters {
  const assignee = str(args, "assignee");
  const parent = parentArg(args);
  return {
    statuses: statuses === undefined ? null : [...statuses],
    assignee: assignee === undefined ? null : assignee === POOL ? { kind: "pool" } : { kind: "role", value: assignee },
    priority: priorityArg(args) ?? null,
    label: str(args, "label") ?? null,
    kind: kindArg(args) ?? null,
    parent: parent === undefined ? null : parent === null ? { kind: "no-epic" } : { kind: "epic", value: parent },
  };
}

const FILTER_ARGS = [
  { name: "assignee", type: "string", description: `Only this role's tasks; "${POOL}" for the unassigned` },
  { name: "priority", type: "string", description: "Only tasks of this priority: high | normal | low" },
  { name: "label", type: "string", description: "Only tasks carrying this label" },
  { name: "kind", type: "string", description: "Only tasks of this kind: task | epic" },
  { name: "parent", type: "string", description: "Only the tasks under this epic (task-N); \"none\" for those under no epic" },
] as const;

const MORE_NOTE = "`more` counts what is left for task.history: comments, the change log, earlier briefs";

function listCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.list",
    title: `List the team's tasks in the statuses you name — per task: id, title, status, priority, assignee (null = pool), author, blockedBy, labels, issuable (can be started now: in todo with every blocker done or cancelled), artifacts (count), updated; an epic adds kind and progress (its tasks done, open, cancelled — counted, never stored), a task under an epic adds parent; kind=epic lists the epics alone, parent=<epic> an epic's tasks. ${MORE_NOTE}. Closed work (done, cancelled) only when you name it; task.search finds a task by its words`,
    args: [
      { name: "status", type: "string", required: true, description: "One or several statuses, comma-separated: backlog, todo, in-progress, blocked, review, done, cancelled" },
      ...FILTER_ARGS,
      TEAM_ARG,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const filters = filtersOf(args, statusesArg(args, true));
      const done = await read(deps, who, args, { kind: "list", filters });
      return answered(listAnswer(answerOf(done, "list").tasks), done.rev);
    },
  };
}

/** How many hits a search returns unless told otherwise. */
const SEARCH_LIMIT = 20;

function searchCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.search",
    title: `Find the team's tasks by their words — title, brief and comments, closed work included — best match first, each with where it matched (its brief, or comment n) and the words around it. ${MORE_NOTE}`,
    args: [
      { name: "query", type: "string", required: true, description: "The words to find; a word being typed matches as a prefix" },
      { name: "status", type: "string", description: "Only these statuses, comma-separated" },
      ...FILTER_ARGS,
      { name: "limit", type: "number", description: `At most this many hits (${SEARCH_LIMIT} by default)` },
      TEAM_ARG,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const team = namedTeam(args, who);
      const query = str(args, "query");
      if (query === undefined) throw new Error("say what to find");
      const filters = filtersOf(args, statusesArg(args, false));
      const limit = typeof args.limit === "number" && args.limit > 0 ? Math.floor(args.limit) : SEARCH_LIMIT;
      let found: Answered<Hit[]>;
      try {
        found = await deps.doors.find(who.source, who.asker, team?.id ?? null, { query, filters, limit });
      } catch (refused: unknown) {
        if (isNotRead(refused)) throw new Error(notReadWords(refused));
        throw refused;
      }
      return answered(hitsAnswer(found.answer), found.rev);
    },
  };
}

function getCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.get",
    title: `Read one task as it stands: its brief whole, its thread while it is open, blockers with their statuses, what it unblocks, issuable (can be started now), parent (its epic, or null), copiedFrom (the key it was copied from, "gone" if that task left the board, null if it is no copy) and copies. An epic adds progress (its tasks done, open, cancelled); its tasks themselves come from task.list parent=<epic> status=…, by the statuses you want. Progress is counted from its tasks each time: a change under an epic is the task's in task.since, not the epic's. ${MORE_NOTE} — a closed task's comments are there too`,
    args: [{ name: "id", type: "string", required: true, description: "The task id (task-N)" }],
    run: async (args, source) => {
      const who = caller(source, deps);
      const done = await read(deps, who, args, { kind: "get", id: taskIdArg(args) });
      return answered({ task: fullAnswer(answerOf(done, "get").task) }, done.rev);
    },
  };
}

const HISTORY_KINDS = ["log", "comments", "briefs"] as const;

function historyCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.history",
    title: "A task's past, one kind at a time: its change log (who moved what, when — a brief edit names the versions), its comments, or its earlier briefs (each version's text)",
    args: [
      { name: "id", type: "string", required: true, description: "The task id (task-N)" },
      { name: "kind", type: "string", description: "log (default) | comments | briefs" },
      { name: "field", type: "string", description: "For the log: only changes of this field (status, assignee, body, …)" },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const kind = str(args, "kind") ?? "log";
      if (!isOneOf(HISTORY_KINDS, kind)) throw new Error(`kind must be ${HISTORY_KINDS.join(", ")}, not "${kind}"`);
      const id = taskIdArg(args);
      const past = kind === "log" ? { kind, field: str(args, "field") ?? null } : { kind };
      const done = await read(deps, who, args, { kind: "history", id, past });
      return answered(pastAnswer(answerOf(done, "history").past), done.rev);
    },
  };
}

/** A mark as the call gives it, as the board takes it. */
function markOf(text: string): Mark | null {
  if (/^\d+$/.test(text)) return { kind: "rev", value: Number(text) };
  const at = parseInstant(text);
  return at === null ? null : { kind: "at", value: at };
}

function sinceCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.since",
    title: `What changed on the team's board since a mark: the tasks touched since then, as task.list rows, each with what changed — changed.new (made since), changed.comments (how many it gained), changed.fields (what its log says moved). The mark is a rev — every task answer carries the board's, exact — or a time (ISO 8601, "2026-10-06T10:00"), which counts a task changed at that moment as changed. ${MORE_NOTE}`,
    args: [
      { name: "since", type: "string", required: true, description: "A rev from an earlier answer, or an ISO time" },
      TEAM_ARG,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const text = str(args, "since") ?? "";
      const mark = markOf(text);
      if (mark === null) throw new Error(`"${text}" is neither a rev nor a time — give a rev from an earlier answer, or an ISO time`);
      const done = await read(deps, who, args, { kind: "since", mark });
      return answered(sinceAnswer(answerOf(done, "since").tasks), done.rev);
    },
  };
}

function briefCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.brief",
    title: "For whoever runs the team's board: the board at a glance — how many tasks stand in each open status, and what waits on your decision (tasks in review to accept or send back, tasks blocked), with the board's rev for task.since",
    args: [TEAM_ARG],
    run: async (args, source) => {
      const who = caller(source, deps);
      const done = await read(deps, who, args, { kind: "brief" });
      return answered(briefAnswer(answerOf(done, "brief").brief), done.rev);
    },
  };
}

/** The status argument as task.update describes it — the assignee's steps
 * read off the board's own table, so the words cannot drift from the moves
 * the board allows. */
export const STATUS_ARG = `${TASK_STATUSES.join(" | ")}. Your own task: ${WORKER_STEPS.map(([from, to]) => `${from} → ${to}`).join(", ")}. A pool task is taken by whoever starts it. Whoever runs the team's board also moves a task between any open statuses — work sent back to todo or backlog goes back to the pool — accepts it (review → done), reopens a closed one into todo or backlog, and cancels. Entering work from the queue or a block, and accepting it, wait for every blocker to be done or cancelled. An epic is done or cancelled only once every task under it is closed, and a task under a closed epic reopens only after the epic — for everyone. A refused move says where the task can go from where it is`;

function updateCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.update",
    title: "Change a task: move it along, reassign it, edit its fields",
    args: [
      { name: "id", type: "string", required: true, description: "The task id (task-N)" },
      { name: "status", type: "string", description: STATUS_ARG },
      { name: "assignee", type: "string", description: `A role address on the team; "${POOL}" to unassign` },
      { name: "priority", type: "string", description: "high | normal | low" },
      { name: "title", type: "string", description: "A new title" },
      { name: "body", type: "string", description: "A new brief" },
      { name: "blockedBy", type: "string", description: "Task ids this one waits on, comma-separated; empty string for none" },
      { name: "artifacts", type: "string", description: "Artifact ids attached, comma-separated; empty string for none" },
      { name: "labels", type: "string", description: "The task's labels, comma-separated, replacing the set; empty string for none. The assignee labels its own task; whoever runs the team's board any" },
      { name: "parent", type: "string", description: "The epic it is under (task-N), \"none\" for none — whoever runs the team's board moves a task between epics. Applied before status: to close a task and put it under a closed epic, close it first in its own call" },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      // The board applies a status move after the rest of the batch,
      // whatever order the changes come in.
      const changes: TaskChange[] = [];
      const assignee = str(args, "assignee");
      if (assignee !== undefined) changes.push({ kind: "assign", assignee: assignee === POOL ? null : assignee });
      const priority = priorityArg(args);
      if (priority !== undefined) changes.push({ kind: "priority", to: priority });
      if (typeof args.title === "string") changes.push({ kind: "title", to: args.title });
      if (typeof args.body === "string") changes.push({ kind: "body", to: args.body });
      const blockedBy = ids(args, "blockedBy");
      if (blockedBy !== undefined) changes.push({ kind: "blockedBy", to: blockedBy });
      const artifacts = ids(args, "artifacts");
      if (artifacts !== undefined) changes.push({ kind: "artifacts", to: artifacts });
      const labels = ids(args, "labels");
      if (labels !== undefined) changes.push({ kind: "labels", to: labels });
      const parent = parentArg(args);
      if (parent !== undefined) changes.push({ kind: "parent", to: parent });
      const status = statusArg(args);
      if (status !== undefined) changes.push({ kind: "status", to: status });
      if (changes.length === 0) {
        throw new Error("nothing to change — pass at least one of status, assignee, priority, title, body, blockedBy, artifacts, labels, parent");
      }
      const applied = await intend(deps, who, { kind: "change", id, changes });
      const { task, changed } = touched(applied);
      return changedAnswer(task, changed, savedFrom(applied), applied.storeRev);
    },
  };
}

function commentCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.comment",
    title: "Add to a task's thread — it stays with the task",
    args: [
      { name: "id", type: "string", required: true, description: "The task id (task-N)" },
      { name: "body", type: "string", required: true, description: "The comment (≤4000 characters)" },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      const body = typeof args.body === "string" ? args.body : "";
      const applied = await intend(deps, who, { kind: "change", id, changes: [{ kind: "comment", body }] });
      return commentedAnswer(touched(applied).task, savedFrom(applied), applied.storeRev);
    },
  };
}

export function registerTaskCommands(registry: CommandRegistry, deps: TaskCommandDeps): () => void {
  const disposers = [
    createCommand,
    duplicateCommand,
    transferCommand,
    listCommand,
    searchCommand,
    getCommand,
    historyCommand,
    sinceCommand,
    briefCommand,
    updateCommand,
    commentCommand,
  ].map((command) => registry.register(command(deps)));
  return () => {
    for (const dispose of disposers) dispose();
  };
}
