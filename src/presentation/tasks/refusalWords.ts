/**
 * A refusal of the board's rules, in the words its asker can act on: facts
 * about the board and the one honest next step — never an instruction about
 * what the asker should have wanted. The ONE switch over the rules' kinds;
 * the agents' answers, the page's notices and the withdrawn changes all say
 * them through it.
 */
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { BoardRefusal } from "../../ipc/generated/tasks/BoardRefusal";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { ReadRefusal } from "../../ipc/generated/tasks/ReadRefusal";
import type { Refusal } from "../../ipc/generated/tasks/Refusal";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import { TASKS_OFF_WORDS, boardRefusalWords, storeErrorWords, unreadWords } from "./boardWords";
import { blockerLinkWords, openWorkWords } from "./words";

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
export function refusalWords(refusal: Refusal): string {
  return isBoardRefusal(refusal) ? boardRefusalWords(refusal) : taskRefusalWords(refusal);
}

/** A read the board refused, in the words its asker can act on. */
export function readRefusalWords(refusal: ReadRefusal): string {
  switch (refusal.kind) {
    case "unknown-task":
      return boardRefusalWords(refusal);
    case "task":
      return taskRefusalWords(refusal.refusal);
    case "not-a-label":
      return `"${refusal.label}" is not a label`;
    case "unknown-field":
      return `"${refusal.field}" is not a field a task's log records — status, assignee, body, …`;
    case "mark-ahead":
      return `rev ${refusal.mark} is past the board, which stands at ${refusal.count} — read it again and take the rev its answer gives`;
    case "manages-no-board":
      return `task.brief is for ${RUNS_THE_BOARD} — your own tasks: task.list status=todo,in-progress,review,blocked assignee=<you>`;
  }
}

/** A read not answered: the board's refusal, the read's own, or the
 * store's for a search. */
export function notReadWords(why: NotRead): string {
  switch (why.kind) {
    case "board":
      return unreadWords(why.refusal);
    case "read":
      return readRefusalWords(why.refusal);
    case "store":
      return storeErrorWords(why.refusal);
  }
}

/** An intent that was not applied, as its asker hears it: refused, or
 * never decided — the boards off, the ask never sent, or sent and never
 * answered. Only the last may have been done, and the words say so. */
export function notAppliedWords(asked: Exclude<Asked, { kind: "applied" }>): string {
  switch (asked.kind) {
    case "refused":
      return refusalWords(asked.refusal);
    case "off":
      return TASKS_OFF_WORDS;
    case "not-sent":
      return "the board did not get this — nothing was done; try again";
    case "unanswered":
      return "the board did not answer — it may have been done; look at the task before trying again";
  }
}

function isBoardRefusal(refusal: Refusal): refusal is BoardRefusal {
  return refusal.kind in BOARD_KINDS;
}

/** Who holds a power over the board: whichever members' roles grant running
 * it — the briefing names them on each team, so the words name the power,
 * never one address that may not hold it. */
const RUNS_THE_BOARD = "whoever runs this team's board";

/** A refusal of the board's rules. */
export function taskRefusalWords(refusal: TaskRefusal): string {
  switch (refusal.kind) {
    case "no-team-named":
      return "no team was named — a task lives on a team's board; say whose";
    case "not-on-team":
      return "that is another team's board — you read and write only your own team's";
    case "not-your-task":
      return refusal.assignee === null
        ? "that task is in the pool but not waiting in todo — it cannot be taken now"
        : `that task is ${refusal.assignee}'s — you move only your own; ${RUNS_THE_BOARD} can reassign it`;
    case "not-yours-to-assign":
      return `${refusal.field} is set by ${RUNS_THE_BOARD} — you may create a task for yourself or the pool, or ask them`;
    case "not-yours-to-move":
      return `that move is for ${RUNS_THE_BOARD} — accepting, reopening, cancelling and moving a task off its assignee's ladder (back to todo or the backlog, a pause, a block before it starts); move yours along and tell them what you need`;
    case "illegal-transition": {
      const said = `a task cannot go from ${refusal.from} to ${refusal.to}`;
      if (refusal.reachable === undefined) return said;
      return refusal.reachable.length === 0
        ? `${said}, and from ${refusal.from} no move is yours`
        : `${said} — from ${refusal.from} it can go to ${refusal.reachable.join(", ")}`;
    }
    case "blocked-by-open":
      return `still blocked by ${refusal.blockers.join(", ")} — they must be done or cancelled first`;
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
      return `${refusal.ids.join(", ")} already waits on this task — that would be a cycle`;
    case "field-cap":
      return `${refusal.field} is ${refusal.length} characters — at most ${refusal.max}; shorten it by ${refusal.length - refusal.max}`;
    case "blank":
      return `${refusal.field} must not be blank`;
    case "bad-label":
      return `"${refusal.label}" is not a label — one word of lowercase letters and digits, dashes between, at most ${refusal.max} characters`;
    case "not-yours-to-label":
      return refusal.assignee === null
        ? `that task is in the pool — its labels are set by ${RUNS_THE_BOARD} until somebody holds it`
        : `that task is ${refusal.assignee}'s — its labels are set by them and by ${RUNS_THE_BOARD}`;
    case "bad-create-status":
      return `a task is created in ${refusal.allowed.join(" or ")}, not "${refusal.status}"`;
    case "too-many-labels":
      return `a task carries at most ${refusal.max} labels — take one off first`;
    case "counter-exhausted":
      return "this board's id counter is exhausted — start a new workspace board";
    case "transfer-closed":
      return `a ${refusal.status} task has nothing left to hand over — duplicate it to start the work again elsewhere`;
    case "transfer-same-team":
      return "that task is already on that team's board";
    case "not-yours-to-transfer":
      return `handing a task to another team is for ${RUNS_THE_BOARD} — ask them`;
    case "unknown-epic":
      return `no task ${refusal.id} on this team's board — a task's epic is an epic of its own team (task.list kind=epic lists them)`;
    case "not-an-epic":
      return `${refusal.id} is a task, not an epic — a task goes under an epic`;
    case "epic-under-epic":
      return "an epic goes under no epic — epics are one level: an epic, and its tasks";
    case "cross-team-epic":
      return `${refusal.id} is on another team's board — a task's epic is on its own board`;
    case "closed-epic":
      return `the epic ${refusal.id} is closed — open work enters no closed epic; reopen ${refusal.id} first`;
    case "cyclic-epic":
      return `${refusal.ids.join(", ")} would wait on the epic ${refusal.id} — which closes only after its tasks; that would be a cycle`;
    case "epic-has-open-work":
      return `this epic still has open work — ${openWorkWords(refusal.open)}; close or move them first (task.list parent=<epic> lists them all)`;
    case "bad-create-kind":
      return `a task is made as ${refusal.allowed.join(" or ")}, not "${refusal.value}"`;
    case "transfer-linked": {
      const links = blockerLinkWords(refusal).join("; ");
      return `a task linked by blockers stays on its team — ${links}; unlink first (blockers do not cross teams)`;
    }
  }
}
