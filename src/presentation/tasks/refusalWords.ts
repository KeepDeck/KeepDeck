/**
 * A refusal of the board's rules, in the words its reader can act on: facts
 * about the board and the one honest next step — never an instruction about
 * what the asker should have wanted. The ONE switch over the rules' kinds;
 * the agents' answers, the page's notices and the withdrawn changes all say
 * them through it. A phrase has one core. Its reader changes the first
 * letter, the names of the statuses, and where it sends them to look.
 */
import type { AskedAct } from "../../ipc/generated/tasks/AskedAct";
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { ReadRefusal } from "../../ipc/generated/tasks/ReadRefusal";
import type { Refusal } from "../../ipc/generated/tasks/Refusal";
import type { TaskField } from "../../ipc/generated/tasks/TaskField";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { listed } from "../../domain/listed";
import { sentence } from "../sentence";
import type { NotDone } from "./actRefusal";
import { TASKS_OFF_WORDS, boardRefusalWords, storeErrorWords, unreadWords } from "./boardWords";
import { taskKeysIn } from "./taskKeys";
import { STATUS_LABEL, blockerLinkWords, isStatus, openWorkWords, statusInSentence, toStatusWords } from "./words";

/** Whom the words are for. */
export type Reader = { kind: "person" } | AgentReader;

/** An agent, answered inside a line of the tool's: statuses by the codes its
 * tools take, whom to turn to by address, and the call that shows more. */
export interface AgentReader {
  kind: "agent";
  /** Its own address on its team. */
  address: string;
  /** Whose roles on its team run the board; nobody's, it may be. */
  runners: readonly string[];
  /** The board's statuses of work not finished, for a call it is sent to. */
  open: readonly TaskStatus[];
  /** It asked for a new task, not for a change of one. */
  creating: boolean;
}

/** The person at the screen: statuses by their labels, and no tool named. */
export const PERSON: Reader = { kind: "person" };

/** A call an agent is sent to: data, so what is advised can be tried. */
export interface Advice {
  tool: string;
  args: Readonly<Record<string, string>>;
}

/** Every call a refusal sends an agent to, by the refusal's kind. */
export const ADVICE = {
  "epic-has-open-work": ({ open }: AgentReader, epic: string): Advice => ({ tool: "task.list", args: { status: open.join(","), parent: epic } }),
  "manages-no-board": ({ open, address }: AgentReader): Advice => ({ tool: "task.list", args: { status: open.join(","), assignee: address } }),
};

/** The call as an agent writes one: `task.list status=todo,review parent=task-6`. */
const adviceWords = ({ tool, args }: Advice) => [tool, ...Object.entries(args).map(([name, value]) => `${name}=${value}`)].join(" ");

/** The board's own refusals, as opposed to its rules': every kind, so a
 * kind the board adds is named here before it compiles. */
const BOARD_KINDS: Record<BoardRefusal["kind"], true> = {
  "unknown-task": true,
  "unknown-team": true,
  "read-only": true,
  unreadable: true,
  loading: true,
  off: true,
  closing: true,
  forgotten: true,
  closed: true,
};

/** Either refusal a board hands over: its own, or its rules'. */
export function refusalWords(refusal: Refusal, reader: Reader): string {
  return begun(eitherWords(refusal, reader), reader);
}

function eitherWords(refusal: Refusal, reader: Reader): string {
  return isBoardRefusal(refusal) ? boardRefusalWords(refusal) : taskRefusalWords(refusal, reader);
}

/** The first letter as its reader meets it: a line of its own for a person,
 * where a task's id stays as it is written. */
function begun(words: string, reader: Reader): string {
  return reader.kind === "agent" || taskKeysIn(words)[0]?.from === 0 ? words : sentence(words);
}

/** A read the board refused, in the words its reader can act on. */
function readRefusalWords(refusal: ReadRefusal, reader: Reader): string {
  switch (refusal.kind) {
    case "unknown-task":
      return boardRefusalWords(refusal);
    case "task":
      return taskRefusalWords(refusal.refusal, reader);
    case "unknown-role":
      return `no "${refusal.role}" on this team, and it holds no task of its board — assignee is a role address from the team's roster`;
    case "not-a-label":
      return `"${refusal.label}" is not a label`;
    case "unknown-field":
      return `"${refusal.field}" is not a field a task's log records — status, assignee, body, …`;
    case "mark-ahead":
      return `rev ${refusal.mark} is past the board, which stands at ${refusal.count} — read it again and take the rev its answer gives`;
    case "manages-no-board":
      return `task.brief is for ${whoRuns(reader)}` + (reader.kind === "agent" ? ` — your own tasks: ${adviceWords(ADVICE["manages-no-board"](reader))}` : "");
  }
}

/** A read not answered: the board's refusal, the read's own, or the
 * store's for a search. */
export function notReadWords(why: NotRead, reader: Reader): string {
  switch (why.kind) {
    case "board":
      return begun(unreadWords(why.refusal), reader);
    case "read":
      return begun(readRefusalWords(why.refusal, reader), reader);
    case "store":
      return begun(storeErrorWords(why.refusal), reader);
  }
}

/** An act that was not done, as its reader hears it: refused, or never
 * decided — the boards off, the ask never sent, or sent and never answered.
 * Only the last may have been done, and the words say so. Then what the
 * page asks of others than the board: its store, the registry of artifacts,
 * the clipboard. */
export function notAppliedWords(why: NotDone, reader: Reader): string {
  switch (why.kind) {
    case "refused":
      return refusalWords(why.refusal, reader);
    case "off":
      return begun(TASKS_OFF_WORDS, reader);
    case "not-sent":
      return begun("the board did not get this — nothing was done; try again", reader);
    case "unanswered":
      return begun("the board did not answer — it may have been done; look at the task before trying again", reader);
    case "store":
      return begun(storeErrorWords(why.error), reader);
    case "restore-failed":
      return begun("the task database was not restored — try again; the log says why", reader);
    case "artifact-not-opened":
      return begun("the artifact did not open — try again; the log says why", reader);
    case "id-not-copied":
      return begun("the id was not copied — try again; the log says why", reader);
    case "not-typed":
      return begun(`nothing was typed for ${why.to} — its agent takes no input now`, reader);
    case "withdrawn":
      return begun(`${askedNoun(why.asked)} was withdrawn — ${eitherWords(why.refusal, reader)}`, reader);
  }
}

/** What was asked for, as a thing that can be taken back. */
function askedNoun(asked: AskedAct): string {
  switch (asked.kind) {
    case "move":
      return `the move ${toStatusWords(asked.to)}`;
    case "edit":
      return "the change";
    case "create":
      return "the new task";
    case "duplicate":
      return "the copy";
    case "transfer":
      return "the move to another team";
  }
}

function isBoardRefusal(refusal: Refusal): refusal is BoardRefusal {
  return refusal.kind in BOARD_KINDS;
}

/** Who holds a power over the board: whichever members' roles grant running
 * it, so an agent is told their addresses; the power itself is named to the
 * person, and where nobody holds it. */
const whoRuns = (reader: Reader) => (reader.kind === "agent" && reader.runners.length > 0 ? listed(reader.runners, "or") : "whoever runs this team's board");

/** What the asker does next about a power it lacks: `ask` of those who hold
 * it — or, with nobody to ask, their user hears of it. */
const askThem = (reader: Reader, ask: string) => (reader.kind === "agent" && reader.runners.length === 0 ? "nobody on this team runs its board now, tell your user" : ask);

/** `act`, which only whoever runs the board may do, as it is said to `reader`:
 * done by the one who may, asked of them by the rest. */
function byWhoRuns(reader: Reader, act: string): string {
  if (reader.kind !== "agent" || reader.runners.includes(reader.address)) return act;
  return reader.runners.length === 0 ? `tell your user to ${act}` : `ask ${whoRuns(reader)} to ${act}`;
}

/** The way on for work held by a parent that waits: often only some of what
 * is under it needs `on`, and those are the tasks to wait. Said to an agent,
 * which has no window of links before it. */
function waitWhereNeeded(reader: AgentReader, parent: string, on: readonly string[]): string {
  const [named, it] = [on.join(", "), on.length === 1 ? "it" : "them"];
  // The links in this order: with the parent's taken off first, a subtask that
  // needs it could be started in between.
  return `; if this task can go on without ${named}, ${byWhoRuns(reader, `make the subtasks that need ${it} wait on ${it}, then take ${it} off ${parent}'s blockers`)}`;
}

/** What an agent does that set a field which is not its to set. */
function notYoursToAssign(reader: AgentReader): string {
  return reader.creating
    ? `you may create a task for yourself or the pool, at normal priority; ${askThem(reader, "for anything else ask them")}`
    : askThem(reader, "ask them with mail.send, or say it in task.comment");
}

/** A refusal of the board's rules. One only an agent can get has its words
 * alone: the person who meets it in a withdrawn change reads the same. */
function taskRefusalWords(refusal: TaskRefusal, reader: Reader): string {
  const forAgent = reader.kind === "agent";
  /** An agent sends a `body`; on screen it is the brief. */
  const fieldName = (field: CappedField | TaskField) => (!forAgent && field === "body" ? "brief" : field);
  const named = (status: TaskStatus) => (forAgent ? status : STATUS_LABEL[status]);
  const inside = (status: TaskStatus) => (forAgent ? status : statusInSentence(status));
  const runs = whoRuns(reader);
  /** Where an agent looks further; the person has it on the screen. */
  const look = (advice: (agent: AgentReader) => Advice, shows: string) => (reader.kind === "agent" ? ` (${adviceWords(advice(reader))} ${shows})` : "");
  switch (refusal.kind) {
    case "no-team-named":
      return "no team was named — a task lives on a team's board; say whose";
    case "not-on-team":
      return "that is another team's board — you read and write only your own team's";
    case "not-your-task":
      return refusal.assignee === null
        ? `that task is in the pool but not waiting in ${named("todo")} — it cannot be taken now`
        : `that task is ${refusal.assignee}'s — you move only your own; ${askThem(reader, `${runs} can reassign it`)}`;
    case "not-yours-to-assign":
      return `${fieldName(refusal.field)} is set by ${runs}` + (reader.kind === "agent" ? ` — ${notYoursToAssign(reader)}` : "");
    case "not-yours-to-move":
      return `that move is for ${runs} — accepting, reopening, cancelling and moving a task off its assignee's ladder (back to ${named("todo")} or the backlog, a pause, a block before it starts); move yours along; ${askThem(reader, "tell them what you need")}`;
    case "illegal-transition": {
      const said = `a task cannot go from ${named(refusal.from)} to ${named(refusal.to)}`;
      if (refusal.reachable === undefined) return said;
      return refusal.reachable.length === 0
        ? `${said}, and from ${named(refusal.from)} no move is yours`
        : `${said} — from ${named(refusal.from)} it can go to ${refusal.reachable.map(named).join(", ")}`;
    }
    case "blocked-by-open":
      return `still blocked by ${refusal.blockers.join(", ")} — ${refusal.blockers.length === 1 ? "it" : "they"} must be done or cancelled first`;
    case "parent-waits":
      // Only an old board has such a wait, and to wait for it leads nowhere.
      if (refusal.own.length > 0) {
        const own = refusal.own.join(", ");
        return `the parent ${refusal.id} waits on its own ${refusal.own.length === 1 ? "subtask" : "subtasks"} ${own} — ${byWhoRuns(reader, `take ${own} off what ${refusal.id} waits on`)}`;
      }
      return refusal.blockers.length === 0
        ? `the parent ${refusal.id} is ${inside("blocked")} — no work under it starts while it stands there`
        : `the parent ${refusal.id} waits on ${refusal.blockers.join(", ")} — no work under it starts before ${refusal.blockers.length === 1 ? "it is" : "they are"} done or cancelled` +
            (reader.kind === "agent" ? waitWhereNeeded(reader, refusal.id, refusal.blockers) : "");
    case "already-claimed":
      return `that task is already ${refusal.assignee}'s`;
    case "claim-needs-an-agent":
      return "only an agent claims a task";
    case "assignee-not-on-team":
      return `no "${refusal.assignee}" on this team — an assignee is a role address from the team's roster`;
    case "unknown-blocker":
      return `no such task: ${refusal.ids.join(", ")}`;
    case "cross-team-blocker":
      return `${refusal.ids.join(", ")} is on another team's board — a blocker must be on the same board`;
    case "self-blocker":
      return "a task cannot block itself";
    case "cyclic-blocker":
      return `${refusal.ids.join(", ")} already waits on this task, or on work under it — that would be a cycle`;
    case "subtask-blocker":
      return `${refusal.ids.join(", ")} ${refusal.ids.length === 1 ? "is" : "are"} under this task, which closes only after all under it — a task cannot wait on its own subtask`;
    case "field-cap":
      return `${fieldName(refusal.field)} is ${refusal.length} characters — at most ${refusal.max}; shorten it by ${refusal.length - refusal.max}`;
    case "blank":
      return `${fieldName(refusal.field)} must not be blank`;
    case "bad-label":
      return `"${refusal.label}" is not a label — one word of lowercase letters and digits, dashes between, at most ${refusal.max} characters`;
    case "not-yours-to-label":
      return refusal.assignee === null
        ? `that task is in the pool — its labels are set by ${runs} until somebody holds it`
        : `that task is ${refusal.assignee}'s — its labels are set by them and by ${runs}`;
    case "bad-create-status":
      return `a task is created in ${refusal.allowed.map(named).join(" or ")}, not "${isStatus(refusal.status) ? named(refusal.status) : refusal.status}"`;
    case "too-many-labels":
      return `a task carries at most ${refusal.max} labels — take one off first`;
    case "counter-exhausted":
      return "this board's id counter is exhausted — start a new workspace board";
    case "transfer-closed":
      return `a ${inside(refusal.status)} task has nothing left to hand over — duplicate it to start the work again elsewhere`;
    case "transfer-same-team":
      return "that task is already on that team's board";
    case "not-yours-to-transfer":
      return `handing a task to another team is for ${runs} — ${askThem(reader, "ask them")}`;
    case "unknown-epic":
      return `no task ${refusal.id} on this team's board — a task's parent is a task of its own team${forAgent ? "; task.search finds one by its words" : ""}`;
    case "cross-team-epic":
      return `${refusal.id} is on another team's board — a task's parent is on its own board`;
    case "closed-epic":
      return `${refusal.id} is closed — open work goes under no closed task; reopen ${refusal.id} first`;
    case "cyclic-epic": {
      if (refusal.ids.includes(refusal.id)) return `${refusal.id} cannot be both the parent and a blocker — a task cannot wait on its own parent`;
      // The task to go under it, or one it is to wait on: which of the two
      // the refusal does not say, nor whether that one waits or stands over the
      // parent, nor how far either has come. Another parent is a way out of all.
      const late = refusal.ids.join(", ");
      const off = refusal.ids.length === 1 ? `${late} off if it is a blocker` : "them off if they are blockers";
      return `${late} ${refusal.ids.length === 1 ? "comes" : "come"} after ${refusal.id}, and ${refusal.id} closes only after the tasks under it — that would be a cycle; pick another parent, or take ${off}`;
    }
    case "epic-within-task":
      return refusal.id === refusal.task ? "a task cannot go under itself" : `${refusal.id} is under ${refusal.task} — a task cannot go under its own subtask`;
    case "epic-waits-on-task": {
      const { task, waits } = refusal;
      const on = refusal.blockers.join(", ");
      // True of a closed one too: it holds nobody now, and may be reopened.
      const [is, it] = refusal.blockers.length === 1 ? ["is", "it"] : ["are", "them"];
      const never = on === task ? "its own subtask as a blocker" : "as a blocker its own subtask, or what is under one or comes after it";
      return `${on} ${is} among the blockers of ${waits} — a task cannot have ${never}; take ${it} off there first`;
    }
    case "epic-has-open-work":
      return `this task still has open work under it — ${openWorkWords(refusal.open, inside)}; close or move ${refusal.open.length === 1 ? "it" : "them"} first${look((agent) => ADVICE["epic-has-open-work"](agent, refusal.id), "lists them all")}`;
    case "epic-has-work-under-way":
      return `work under ${refusal.id} is under way — ${openWorkWords(refusal.work, inside)}; send ${refusal.work.length === 1 ? "it" : "them"} back or finish ${refusal.work.length === 1 ? "it" : "them"} first`;
    case "bad-create-kind":
      return `kind is ${refusal.allowed.join(" or ")}, not "${refusal.value}" — every task is made alike; leave it out`;
    case "transfer-linked": {
      // The person was asked about the links there were (its confirm), and
      // reads there those there are.
      if (reader.kind === "person") return "its blocker links have changed meanwhile — check them, then transfer it again";
      const links = blockerLinkWords(refusal).join("; ");
      return `a task linked by blockers stays on its team — ${links}; unlink first (blockers do not cross teams)`;
    }
  }
}
