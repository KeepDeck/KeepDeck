/**
 * The task commands — `task.create`, `task.duplicate`, `task.transfer`,
 * `task.list`, `task.search`, `task.get`, `task.history`, `task.since`,
 * `task.brief`, `task.update`, `task.comment` — what an agent uses to put
 * work on the project board and read it back, and therefore the MCP tools
 * it sees for it.
 *
 * What an answer costs follows the work in flight and what changed, never
 * the board's age (task-221): a list names the statuses it wants, closed
 * work is read only when asked for, a task's history is its own command,
 * and every answer carries counts (`more`) of what it left for another
 * call — the agent sees it is there, and fetches it when it needs it.
 *
 * Registered while the deck's MCP socket is up. A call made while the boards
 * are not open answers why. Every command reads WHO IS CALLING and refuses
 * anyone it cannot place on a team. The pane selects the project and team.
 * The board decides what that team can change.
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
import type { CommandArgs, CommandRegistry, CommandSource, CommandSpec } from "../../domain/commands";
import { type Team, type Workspace } from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import { holdersOf, seatsOnTeam, senderOf } from "../../domain/mail";
import { isNotRead } from "../../ipc/tasks";
import type { Asker } from "../../ipc/generated/shell/Asker";
import type { AgentAnswer } from "../../ipc/generated/tasks/AgentAnswer";
import type { AgentRead } from "../../ipc/generated/tasks/AgentRead";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Filters } from "../../ipc/generated/tasks/Filters";
import type { Hit } from "../../ipc/generated/tasks/Hit";
import type { Mark } from "../../ipc/generated/tasks/Mark";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { TaskChange } from "../../ipc/generated/tasks/TaskChange";
import type { TaskSearch } from "../../ipc/generated/tasks/TaskSearch";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { CAPS, OPEN_STATUSES, POOL, TASK_KINDS, TASK_PRIORITIES, TASK_STATUSES, WORKER_STEPS } from "../../ipc/generated/tasks/ladder";
import { parseInstant } from "@keepdeck/plugin-api";
import {
  answered,
  briefAnswer,
  changedAnswer,
  commentedAnswer,
  copiedAnswer,
  createdAnswer,
  fullAnswer,
  hitsAnswer,
  listAnswer,
  pastAnswer,
  savedOf,
  sinceAnswer,
} from "../../presentation/tasks/agentAnswerView";
import { BAD_ARGUMENT, toolWords, type ToolRules } from "../../presentation/tasks/agentWords";
import { notAppliedWords, notReadWords, refusalWords, type AgentReader } from "../../presentation/tasks/refusalWords";
import { isTaskKey } from "../../presentation/tasks/taskKeys";
import { mintTaskUid } from "../ids";
import { agentCaller } from "./boardCaller";
import { isOneOf } from "../../domain/json";

/** The boards' doors an agent's call goes through. */
export interface AgentDoors {
  /** A read of the caller's own board; refused with a `NotRead`. */
  read(source: WriteSource, asker: Asker, roster: string[], read: AgentRead): Promise<Answered<AgentAnswer>>;
  /** A search of the project's tasks; refused with a `NotRead`. */
  find(source: WriteSource, asker: Asker, roster: string[], search: TaskSearch): Promise<Answered<Hit[]>>;
  /** An intent, decided by the board of `source`'s workspace. */
  intent(source: WriteSource, asker: Asker, roster: string[], op: Op): Promise<Asked>;
}

export interface TaskCommandDeps {
  /** The deck as it stands, as workspaces and nothing else. */
  workspaces(): readonly Workspace[];
  doors: AgentDoors;
}

/** How many hits a search returns unless told otherwise. */
const SEARCH_LIMIT = 20;

/** The board's own rules, as its machine wrote them. */
const RULES: ToolRules = { statuses: TASK_STATUSES, open: OPEN_STATUSES, priorities: TASK_PRIORITIES, caps: CAPS, steps: WORKER_STEPS, pool: POOL };

const WORDS = toolWords(RULES, SEARCH_LIMIT);
const VERSION_ARG = { name: "expectedAssignmentV", type: "number", description: WORDS.expectedAssignmentV } as const;
const PARENT_VERSION_ARG = { name: "parentAssignmentV", type: "number", description: WORDS.parentAssignmentV } as const;
const SCOPE_ARG = { name: "scope", type: "string", description: WORDS.scope } as const;
const SCOPES = ["team", "project"] as const;

/** Who is calling, placed on the deck: its workspace, its team, and how it
 * asks its board. */
interface Caller {
  workspace: Workspace;
  team: Team;
  source: WriteSource;
  asker: Asker;
  roster: string[];
  /** Its address on its team. */
  address: string;
}

function caller(source: CommandSource, deps: TaskCommandDeps): Caller {
  const sender = senderOf(source);
  if (!sender) throw new Error(BAD_ARGUMENT.notAnAgent);
  const placed = agentCaller(deps.workspaces(), sender.paneId);
  if (!placed) throw new Error(BAD_ARGUMENT.notAnAgent);
  return { workspace: placed.workspace, team: placed.team, source: placed.source, asker: placed.asker, roster: placed.roster, address: placed.pane.team.role };
}

/** The caller as the one a refusal is worded for. */
function readerOf(who: Caller, creating = false): AgentReader {
  return { kind: "agent", address: who.address, runners: holdersOf(seatsOnTeam(who.workspace, who.team.id), "manageBoard"), open: OPEN_STATUSES, creating };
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

/** The one of `values` an argument names; absent when not given. A blank is
 * none of them, and is refused as any other such word: dropped, it would
 * leave the caller thinking it had been heard. */
function oneOf<const T extends string>(args: CommandArgs, name: string, values: readonly T[]): T | undefined {
  const value = args[name];
  if (typeof value !== "string") return undefined;
  const named = value.trim();
  if (!isOneOf(values, named)) throw new Error(BAD_ARGUMENT.notOneOf(name, values, named));
  return named;
}

/** The role or the parent an argument names, or null for nobody and none:
 * "pool", "none" and a blank all say so, for either; absent when not given.
 * The one reading of these words, for every command. */
function namedOrNone(value: CommandArgs[string] | undefined): string | null | undefined {
  if (typeof value !== "string") return undefined;
  const named = value.trim();
  return named === "" || named === "none" || named === POOL ? null : named;
}

/** What a change gives for `name`, where a blank is refused: some agents
 * send every optional argument, and one left empty must not take a task from
 * its holder, out from under its parent, or its brief from it, unsaid. */
function changedTo(args: CommandArgs, name: keyof typeof BAD_ARGUMENT.blankChange): string | undefined {
  const value = args[name];
  if (typeof value !== "string") return undefined;
  if (value.trim() === "") throw new Error(BAD_ARGUMENT.blankChange[name](POOL));
  return value;
}

/** A task's key as an argument spells it: `task-N`. Read as the call's
 * argument, so a call that passed a role or prose is told what it did. */
function taskIdArg(args: CommandArgs): string {
  const value = str(args, "id") ?? "";
  if (!isTaskKey(value)) throw new Error(BAD_ARGUMENT.notATaskId(value));
  return value;
}

/** The comment a read of a task's thread starts after; null for the whole
 * thread. Of another past than the thread it says nothing, so it is refused
 * there. */
function afterArg(args: CommandArgs, kind: (typeof HISTORY_KINDS)[number]): number | null {
  const after = args.after;
  if (typeof after !== "number") return null;
  if (kind !== "comments") throw new Error(BAD_ARGUMENT.ofAnotherPast("after", "comments", kind));
  if (!Number.isSafeInteger(after) || after < 0) throw new Error(BAD_ARGUMENT.notACommentNumber(after));
  return after;
}

/** A read of the caller's own board; what it would not read, said in its
 * words. */
async function read(deps: TaskCommandDeps, who: Caller, query: AgentRead): Promise<Answered<AgentAnswer>> {
  try {
    return await deps.doors.read(who.source, who.asker, who.roster, query);
  } catch (refused: unknown) {
    if (isNotRead(refused)) throw new Error(notReadWords(refused, readerOf(who)));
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
  if (asked.kind !== "applied") throw new Error(notAppliedWords(asked, readerOf(who, op.kind === "create")));
  return asked;
}

/** The task an applied intent touched first — the one it was about. */
function touched(applied: Applied): Applied["tasks"][number] {
  const first = applied.tasks[0];
  if (!first) throw new Error("the board applied the intent and named no task");
  return first;
}

/** A write's being saved, as the board answered it. */
const savedFrom = (applied: Applied) => savedOf(applied.unsaved, applied.retrying);

/** Only "project" means no team. The board checks the exact ID. */
function destinationArg(args: CommandArgs): string | null {
  const to = str(args, "to");
  if (to === undefined) throw new Error(BAD_ARGUMENT.blankDestination);
  return to === "project" ? null : to;
}

function createCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.create",
    title: WORDS.create.title,
    args: [
      { name: "title", type: "string", required: true, description: WORDS.create.args.title },
      { name: "body", type: "string", description: WORDS.create.args.body },
      { name: "to", type: "string", description: WORDS.create.args.to },
      { name: "assignment", type: "string", description: WORDS.create.args.assignment },
      { name: "assignee", type: "string", description: WORDS.create.args.assignee },
      { name: "priority", type: "string", description: WORDS.create.args.priority },
      { name: "blockedBy", type: "string", description: WORDS.create.args.blockedBy },
      { name: "blocks", type: "string", description: WORDS.create.args.blocks },
      { name: "blocksAssignmentV", type: "number", description: WORDS.create.args.blocksAssignmentV },
      { name: "artifacts", type: "string", description: WORDS.create.args.artifacts },
      { name: "labels", type: "string", description: WORDS.create.args.labels },
      { name: "status", type: "string", description: WORDS.create.args.status },
      { name: "kind", type: "string", description: WORDS.create.args.kind },
      { name: "parent", type: "string", description: WORDS.create.args.parent },
      PARENT_VERSION_ARG,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const parent = namedOrNone(args.parent);
      // It says nothing of the task made, so a blank, from an agent that sends
      // every argument, is as good as none.
      const kind = str(args, "kind") === undefined ? undefined : oneOf(args, "kind", TASK_KINDS);
      if (args.to !== undefined && args.assignment !== undefined) throw new Error(BAD_ARGUMENT.twoDestinations);
      const legacy = oneOf(args, "assignment", ["none"]);
      const to = legacy === "none" ? null : args.to === undefined ? undefined : destinationArg(args);
      if (to === null && args.assignee !== undefined) throw new Error(BAD_ARGUMENT.conflictingAssignment);
      const applied = await intend(deps, who, {
        kind: "create",
        task: {
          title: str(args, "title") ?? "",
          body: typeof args.body === "string" ? args.body : undefined,
          ...(to === null ? { assignment: "none" as const } : { teamId: to, assignee: namedOrNone(args.assignee) ?? null }),
          priority: oneOf(args, "priority", TASK_PRIORITIES),
          blockedBy: ids(args, "blockedBy"),
          blocksAssignmentV: versionArg(args, "blocksAssignmentV"),
          artifacts: ids(args, "artifacts"),
          labels: ids(args, "labels"),
          status: typeof args.status === "string" ? args.status.trim() : undefined,
          kind,
          parent: parent ?? undefined,
          parentAssignmentV: versionArg(args, "parentAssignmentV"),
        },
        blocks: str(args, "blocks"),
        uid: mintTaskUid(),
      });
      // The board delivers nothing. Said once, as an offer — the assignee
      // learns of the task only if somebody tells them.
      return createdAnswer(touched(applied).task, { by: who.address, parent: parent ?? null, kind }, savedFrom(applied), applied.storeRev);
    },
  };
}

function duplicateCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.duplicate",
    title: WORDS.duplicate.title,
    args: [{ name: "id", type: "string", required: true, description: WORDS.duplicate.args.id }, VERSION_ARG],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      const applied = await intend(deps, who, { kind: "duplicate", id, uid: mintTaskUid(), expectedAssignmentV: versionArg(args) });
      // What the create's rules left out is the board's answer, said here.
      return copiedAnswer(touched(applied).task, id, applied.notCarried, savedFrom(applied), applied.storeRev);
    },
  };
}

/** Pass through the version the caller saw. Rust decides whether a legacy
 * change without a version is still safe. */
function versionArg(args: CommandArgs, name = "expectedAssignmentV"): number | undefined {
  const value = args[name];
  if (value === undefined) return undefined;
  // The wire takes a u32. Refuse malformed versions before IPC.
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 0xffff_ffff) throw new Error(BAD_ARGUMENT.badVersion(name));
  return value;
}

function transferCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.transfer",
    title: WORDS.transfer.title,
    args: [
      { name: "id", type: "string", required: true, description: WORDS.transfer.args.id },
      { name: "to", type: "string", required: true, description: WORDS.transfer.args.to },
      { ...VERSION_ARG, required: true },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      const to = destinationArg(args);
      const expectedAssignmentV = versionArg(args);
      if (expectedAssignmentV === undefined) throw new Error(refusalWords({ kind: "version-required" }, readerOf(who)));
      const applied = await intend(deps, who, { kind: "reassignTeam", id, to, expectedAssignmentV });
      const { task, changed } = touched(applied);
      return changedAnswer(task, changed, false, savedFrom(applied), applied.storeRev);
    },
  };
}

/** The statuses a call names, one or several ("todo,in-progress") — every
 * one a status there is. */
function statusesArg(args: CommandArgs, required: boolean): TaskStatus[] | undefined {
  const named = ids(args, "status");
  if (named === undefined && !required) return undefined;
  if (named === undefined || named.length === 0) throw new Error(BAD_ARGUMENT.noStatuses(RULES));
  const statuses: TaskStatus[] = [];
  for (const status of named) {
    if (!isOneOf(TASK_STATUSES, status)) throw new Error(BAD_ARGUMENT.notOneOf("status", TASK_STATUSES, status));
    statuses.push(status);
  }
  return statuses;
}

/** The filters every list-shaped answer shares, as the call names them. */
function filtersOf(args: CommandArgs, statuses: readonly TaskStatus[] | undefined): Filters {
  // A blank filter holds the list to nothing, as one not given.
  const assignee = str(args, "assignee") === undefined ? undefined : namedOrNone(args.assignee);
  const parent = str(args, "parent") === undefined ? undefined : namedOrNone(args.parent);
  return {
    statuses: statuses === undefined ? null : [...statuses],
    assignee: assignee === undefined ? null : assignee === null ? { kind: "pool" } : { kind: "role", value: assignee },
    priority: oneOf(args, "priority", TASK_PRIORITIES) ?? null,
    label: str(args, "label") ?? null,
    kind: oneOf(args, "kind", TASK_KINDS) ?? null,
    parent: parent === undefined ? null : parent === null ? { kind: "no-epic" } : { kind: "epic", value: parent },
  };
}

const FILTER_ARGS = [
  { name: "assignee", type: "string", description: WORDS.filter.assignee },
  { name: "priority", type: "string", description: WORDS.filter.priority },
  { name: "label", type: "string", description: WORDS.filter.label },
  { name: "kind", type: "string", description: WORDS.filter.kind },
  { name: "parent", type: "string", description: WORDS.filter.parent },
] as const;

function listCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.list",
    title: WORDS.list.title,
    args: [
      { name: "status", type: "string", required: true, description: WORDS.list.args.status },
      SCOPE_ARG,
      ...FILTER_ARGS,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const filters = filtersOf(args, statusesArg(args, true));
      const done = await read(deps, who, { kind: "list", filters, scope: oneOf(args, "scope", SCOPES) });
      const { tasks, cursor } = answerOf(done, "list");
      return answered(listAnswer(tasks, filters.kind ?? null, cursor), done.rev);
    },
  };
}

function searchCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.search",
    title: WORDS.search.title,
    args: [
      { name: "query", type: "string", required: true, description: WORDS.search.args.query },
      { name: "status", type: "string", description: WORDS.search.args.status },
      ...FILTER_ARGS,
      { name: "limit", type: "number", description: WORDS.search.args.limit },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const query = str(args, "query");
      if (query === undefined) throw new Error(BAD_ARGUMENT.noQuery);
      const filters = filtersOf(args, statusesArg(args, false));
      const limit = typeof args.limit === "number" && args.limit > 0 ? Math.floor(args.limit) : SEARCH_LIMIT;
      let found: Answered<Hit[]>;
      try {
        found = await deps.doors.find(who.source, who.asker, who.roster, { query, filters, limit });
      } catch (refused: unknown) {
        if (isNotRead(refused)) throw new Error(notReadWords(refused, readerOf(who)));
        throw refused;
      }
      return answered(hitsAnswer(found.answer, filters.kind ?? null), found.rev);
    },
  };
}

function getCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.get",
    title: WORDS.get.title,
    args: [{ name: "id", type: "string", required: true, description: WORDS.get.args.id }],
    run: async (args, source) => {
      const who = caller(source, deps);
      const done = await read(deps, who, { kind: "get", id: taskIdArg(args) });
      return answered({ task: fullAnswer(answerOf(done, "get").task) }, done.rev);
    },
  };
}

const HISTORY_KINDS = ["log", "comments", "briefs"] as const;

function historyCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.history",
    title: WORDS.history.title,
    args: [
      { name: "id", type: "string", required: true, description: WORDS.history.args.id },
      { name: "kind", type: "string", description: WORDS.history.args.kind },
      { name: "field", type: "string", description: WORDS.history.args.field },
      { name: "after", type: "number", description: WORDS.history.args.after },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const kind = str(args, "kind") ?? "log";
      if (!isOneOf(HISTORY_KINDS, kind)) throw new Error(BAD_ARGUMENT.notAPast(HISTORY_KINDS, kind));
      const id = taskIdArg(args);
      const after = afterArg(args, kind);
      const field = str(args, "field") ?? null;
      if (field !== null && kind !== "log") throw new Error(BAD_ARGUMENT.ofAnotherPast("field", "log", kind));
      const past = kind === "log" ? { kind, field } : kind === "comments" ? { kind, after } : { kind };
      const done = await read(deps, who, { kind: "history", id, past });
      return answered(pastAnswer(answerOf(done, "history").past), done.rev);
    },
  };
}

/** A mark as the call gives it, as the board takes it. */
function markOf(text: string): Mark | null {
  if (text.startsWith("board/")) return { kind: "cursor", value: text };
  if (/^\d+$/.test(text)) return { kind: "rev", value: Number(text) };
  const at = parseInstant(text);
  return at === null ? null : { kind: "at", value: at };
}

function sinceCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.since",
    title: WORDS.since.title,
    args: [
      { name: "since", type: "string", required: true, description: WORDS.since.args.since },
      SCOPE_ARG,
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const text = str(args, "since") ?? "";
      const mark = markOf(text);
      if (mark === null) throw new Error(BAD_ARGUMENT.notAMark(text));
      const done = await read(deps, who, { kind: "since", mark, scope: oneOf(args, "scope", SCOPES) });
      const { tasks, cursor } = answerOf(done, "since");
      return answered(sinceAnswer(tasks, cursor), done.rev);
    },
  };
}

function briefCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.brief",
    title: WORDS.brief.title,
    args: [],
    run: async (_args, source) => {
      const who = caller(source, deps);
      const done = await read(deps, who, { kind: "brief" });
      return answered(briefAnswer(answerOf(done, "brief").brief), done.rev);
    },
  };
}

function updateCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.update",
    title: WORDS.update.title,
    args: [
      { name: "id", type: "string", required: true, description: WORDS.update.args.id },
      VERSION_ARG,
      { name: "status", type: "string", description: WORDS.update.args.status },
      { name: "assignee", type: "string", description: WORDS.update.args.assignee },
      { name: "priority", type: "string", description: WORDS.update.args.priority },
      { name: "title", type: "string", description: WORDS.update.args.title },
      { name: "body", type: "string", description: WORDS.update.args.body },
      { name: "blockedBy", type: "string", description: WORDS.update.args.blockedBy },
      { name: "expectedBlockers", type: "string", description: WORDS.update.args.expectedBlockers },
      { name: "artifacts", type: "string", description: WORDS.update.args.artifacts },
      { name: "labels", type: "string", description: WORDS.update.args.labels },
      { name: "parent", type: "string", description: WORDS.update.args.parent },
      PARENT_VERSION_ARG,
      { name: "expectedParent", type: "string", description: WORDS.update.args.expectedParent },
      { name: "oldParentAssignmentV", type: "number", description: WORDS.update.args.oldParentAssignmentV },
      { name: "comment", type: "string", description: WORDS.update.args.comment },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      // The board applies a status move after the rest of the batch,
      // whatever order the changes come in.
      const changes: TaskChange[] = [];
      const assignee = namedOrNone(changedTo(args, "assignee"));
      if (assignee !== undefined) changes.push({ kind: "assign", assignee });
      const priority = oneOf(args, "priority", TASK_PRIORITIES);
      if (priority !== undefined) changes.push({ kind: "priority", to: priority });
      if (typeof args.title === "string") changes.push({ kind: "title", to: args.title });
      const body = changedTo(args, "body");
      if (body !== undefined) changes.push({ kind: "body", to: body });
      const blockedBy = ids(args, "blockedBy");
      if (blockedBy !== undefined) changes.push({ kind: "blockedBy", to: blockedBy });
      const artifacts = ids(args, "artifacts");
      if (artifacts !== undefined) changes.push({ kind: "artifacts", to: artifacts });
      const labels = ids(args, "labels");
      if (labels !== undefined) changes.push({ kind: "labels", to: labels });
      const parent = namedOrNone(changedTo(args, "parent"));
      if (parent !== undefined) changes.push({ kind: "parent", to: parent });
      const comment = typeof args.comment === "string" ? args.comment : undefined;
      if (comment !== undefined) changes.push({ kind: "comment", body: comment });
      const status = oneOf(args, "status", TASK_STATUSES);
      if (status !== undefined) changes.push({ kind: "status", to: status });
      if (changes.length === 0) throw new Error(BAD_ARGUMENT.nothingToChange);
      const expectedParent = typeof args.expectedParent === "string" ? args.expectedParent.trim() : undefined;
      if (expectedParent !== undefined && expectedParent !== "none" && !isTaskKey(expectedParent)) throw new Error(BAD_ARGUMENT.badExpectedParent);
      const applied = await intend(deps, who, {
        kind: "change",
        id,
        changes,
        expectedAssignmentV: versionArg(args),
        expectedParent: expectedParent === "none" ? "" : expectedParent,
        parentAssignmentV: versionArg(args, "parentAssignmentV"),
        oldParentAssignmentV: versionArg(args, "oldParentAssignmentV"),
        expectedBlockers: ids(args, "expectedBlockers"),
      });
      const { task, changed } = touched(applied);
      return changedAnswer(task, changed, comment !== undefined, savedFrom(applied), applied.storeRev);
    },
  };
}

function commentCommand(deps: TaskCommandDeps): CommandSpec {
  return {
    id: "task.comment",
    title: WORDS.comment.title,
    args: [
      { name: "id", type: "string", required: true, description: WORDS.comment.args.id },
      VERSION_ARG,
      { name: "body", type: "string", required: true, description: WORDS.comment.args.body },
    ],
    run: async (args, source) => {
      const who = caller(source, deps);
      const id = taskIdArg(args);
      const body = typeof args.body === "string" ? args.body : "";
      const applied = await intend(deps, who, { kind: "change", id, expectedAssignmentV: versionArg(args), changes: [{ kind: "comment", body }] });
      return commentedAnswer(touched(applied).task, savedFrom(applied), applied.storeRev);
    },
  };
}

export function registerTaskCommands(registry: CommandRegistry, deps: TaskCommandDeps): () => void {
  const disposers = [
    createCommand(deps),
    duplicateCommand(deps),
    transferCommand(deps),
    listCommand(deps),
    searchCommand(deps),
    getCommand(deps),
    historyCommand(deps),
    sinceCommand(deps),
    briefCommand(deps),
    updateCommand(deps),
    commentCommand(deps),
  ].map((command) => registry.register(command));
  return () => {
    for (const dispose of disposers) dispose();
  };
}
