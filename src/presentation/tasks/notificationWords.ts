/**
 * What the notification center says about the board, in words: what an agent
 * did to a task, and a change withdrawn after its caller heard it taken. Of
 * each, the parts the bell makes its line and its tip from, and the banner's
 * two texts. The producer (app/tasks/producers) only delivers them.
 */
import type { TaskLine } from "../../domain/notifications";
import type { AskedAct } from "../../ipc/generated/tasks/AskedAct";
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import type { News } from "../../ipc/generated/tasks/News";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { PERSON, refusalWords } from "./refusalWords";
import { STATUS_LABEL, authorName, toStatusWords } from "./words";

/** One notification's words. */
export interface TaskNotificationWords {
  line: TaskLine;
  banner: { title: string; body: string };
}

/** One act, said twice: after whoever did it ("moved task-12 to Review"),
 * and with the task first, for a banner ("task-12 moved to Review"). */
interface Deed {
  what: string;
  headline: string;
}

/** `rest` follows the task in the one and the verb in the other; `done` is
 * the verb's form after the task, where it has one of its own. */
const deed = (did: string, id: string, rest: string, done = did): Deed => ({ what: `${did} ${id}${rest}`, headline: `${id} ${done}${rest}` });

const wordsOf = ({ what, headline }: Deed, line: Omit<TaskLine, "what">): TaskNotificationWords => ({
  line: { ...line, what },
  banner: { title: headline, body: `${whereAndWho(line)} · ${line.title}` },
});

/** Where it happened and who did it: "keepdeck, impl-1". */
export function whereAndWho({ team, who }: Pick<TaskLine, "team" | "who">): string {
  return team === null ? who : `${team}, ${who}`;
}

/** What `news` tells of `task`, on `team`'s board. */
export function newsWords(
  task: Pick<TaskHead, "id" | "title" | "status">,
  { by, what }: Pick<News, "by" | "what">,
  team: string,
  /** The task this one is a copy of, when it is one. */
  copiedFrom?: string,
  teamName?: (id: string) => string,
): TaskNotificationWords {
  const line = { team, who: authorName(by, teamName), title: task.title, status: task.status };
  switch (what.kind) {
    case "created":
      return wordsOf(created(task, copiedFrom), line);
    case "moved":
      return wordsOf(moved(what.step, task.id, task.status), line);
    case "accepted":
      return wordsOf(deed("accepted", task.id, " for the team"), line);
    case "released":
      return wordsOf(deed("returned", task.id, " to the project"), line);
    case "reassigned":
      return wordsOf(deed("moved", task.id, ` from ${teamName?.(what.from) ?? what.from} to ${teamName?.(what.to) ?? what.to}`), line);
    case "transferred":
      return wordsOf(deed("moved", task.id, ` here from ${what.from}`), line);
  }
}

/** Parked, if it went to the backlog: it is not one to take. */
function created({ id, status }: Pick<TaskHead, "id" | "status">, copiedFrom: string | undefined): Deed {
  if (copiedFrom !== undefined) return { what: `copied ${copiedFrom} as ${id}`, headline: `${id} copied from ${copiedFrom}` };
  return status === "backlog" ? deed("parked", id, ` in ${STATUS_LABEL.backlog}`) : deed("put", id, " on the board");
}

/** What `step`, which left the task in `now`, did to it. */
function moved(step: MoveKind, id: string, now: TaskStatus): Deed {
  switch (step) {
    case "queue":
    case "park":
    case "start":
    case "handIn":
    case "accept":
    case "block":
    case "unblock":
    case "cancel":
      return deed("moved", id, ` ${toStatusWords(now)}`);
    case "sendBack":
      return deed("sent", id, ` back ${toStatusWords(now)}`);
    case "takeBack":
      return deed("took", id, " back", "taken");
    case "reopen":
      return deed("reopened", id, "");
    case "transfer":
      return deed("moved", id, " here");
  }
}

/** A change withdrawn after its caller heard it taken: the board read
 * itself again, and the change no longer passed — what it was, and why in
 * the title's place. `team` is its task's, null for one the board has not. */
export function withdrawnWords(
  { tasks, by, asked, refusal }: Pick<Notice, "tasks" | "by" | "asked" | "refusal">,
  team: string | null,
  teamName?: (id: string) => string,
): TaskNotificationWords {
  const what = `withdrawn: ${askedOf(asked, tasks.length === 0 ? "the board" : tasks.join(", "))}`;
  return wordsOf({ what, headline: what }, { team, who: authorName(by, teamName), title: refusalWords(refusal, PERSON), status: null });
}

function askedOf(asked: AskedAct, about: string): string {
  switch (asked.kind) {
    case "move":
      return `${about} ${toStatusWords(asked.to)}`;
    case "edit":
      return `a change to ${about}`;
    case "create":
      return `${about}, a new task`;
    case "duplicate":
      return `${about}, a copy`;
    case "transfer":
      return `${about} to another team`;
  }
}
