/**
 * The task a person has open, followed on its board's view. Its details and
 * what it could be linked to are read from its board (`tasks_task`); the
 * details are then carried on by the Deltas the feed lands. The task is
 * followed by uid and asked for by the key it has now: deciding again can
 * give a task made another key.
 *
 * The details keep contract (e) (task-1038):
 * - An answer is taken when the view stands at or below the answer's
 *   version, and asked again when the view is past it.
 * - The next Delta carries the details on only when its `from` is the
 *   version they stand at. Any other Delta voids them, and they are asked
 *   again: a tail landing over a state between a Delta's ends can leave a
 *   line the board does not have.
 * - A Board that does not stand where the details do voids them too.
 *
 * The links have no history: they are asked again on every Delta that
 * changes tasks and on every held Board, and the newest answer wins.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import { isNotRead } from "../../ipc/tasks";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { Tail } from "../../ipc/generated/tasks/Tail";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import { heldBoard, type Landed } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

export interface OpenTaskDeps {
  feed: Pick<BoardFeed, "view" | "listen">;
  /** What the page reads of the task `id` on the board of `ws`; refused
   * with a `NotRead`. */
  task(ws: string, id: string, read: PageRead): Promise<Answered<PageAnswer>>;
  /** What a door threw that is no code: for the log, never for the person. */
  warn(message: string): void;
}

export interface OpenTask {
  /** The details as last read and carried on; null before the first answer.
   * Kept while they are asked again. */
  details(): TaskDetails | null;
  /** What the task could be linked to, as the newest answer says; null
   * before the first. */
  links(): Links | null;
  /** Why the board would not be read for the task: the details' last
   * refusal until they are read, else the links' until newer links are.
   * A refusal under a key the task has since left is asked again under the
   * key it has now, not said. */
  refused(): NotRead | null;
  /** Called when the details, the links or the refusal change. */
  subscribe(listener: () => void): () => void;
  /** The person closed the task: nothing is asked or followed any more. */
  close(): void;
}

/** Whether the state `(life, version)` comes before `(than, thanVersion)`. */
function before(life: number, version: number, than: number, thanVersion: number): boolean {
  return life < than || (life === than && version < thanVersion);
}

/** `list` from the place `tail` starts on, as the tail says it. */
function spliced<T>(list: T[], tail: Tail<T> | null | undefined): T[] {
  return tail ? [...list.slice(0, tail.from), ...tail.entries] : list;
}

export function openTask(deps: OpenTaskDeps, ws: string, id: string): OpenTask {
  let key = id;
  /** The task followed: the one the view holds under `id` when it is
   * opened, else the one the first answer names. */
  let uid: string | null = Object.values(heldBoard(deps.feed.view(ws))?.tasks ?? {}).find((task) => task.head.id === id)?.head.uid ?? null;
  /** The details, and the state they stand at: no version while they are
   * voided and asked again. */
  let details: { life: number; at: number | null; task: TaskDetails } | null = null;
  /** The newest links taken, and the ask that brought them. */
  let links: { life: number; version: number; links: Links; ask: number } | null = null;
  let detailsRefused: NotRead | null = null;
  /** The links' refusal, and the ask it answered: a later ask's links
   * clear it, and it never stands over them. */
  let linksRefused: { why: NotRead; ask: number } | null = null;
  let linkAsks = 0;
  /** A details ask is out: one at a time, its answer weighed against the
   * view as it stands when it comes. */
  let asking = false;
  let closed = false;
  const listeners = new Set<() => void>();

  const changed = () => {
    for (const listener of [...listeners]) listener();
  };

  /** The key the task has now on the view, by its uid. */
  function keyNow(): string {
    const task = uid === null ? undefined : heldBoard(deps.feed.view(ws))?.tasks[uid];
    if (task) key = task.head.id;
    return key;
  }

  /** What a door threw that is no code, for the log. */
  function warned(error: unknown, what: string): void {
    deps.warn(`tasks: the ${what} of ${key} on ${ws} were not read — ${errorMessage(error)}`);
  }

  function askDetails(): void {
    asking = true;
    const asked = keyNow();
    deps.task(ws, asked, { kind: "details" }).then(
      (answered) => {
        if (closed) return;
        asking = false;
        if (answered.answer.kind !== "details") return;
        // Whatever state it was read at, it names the task followed.
        uid = answered.answer.task.uid;
        const view = deps.feed.view(ws);
        if (view && before(answered.life, answered.version, view.life, view.version)) {
          askDetails();
          return;
        }
        key = answered.answer.task.id;
        details = { life: answered.life, at: answered.version, task: answered.answer.task };
        detailsRefused = null;
        changed();
      },
      (error: unknown) => {
        if (closed) return;
        asking = false;
        if (!isNotRead(error)) {
          warned(error, "details");
        } else if (keyNow() !== asked) {
          // Refused under a key the task has since left: asked again under
          // the one it has now.
          askDetails();
        } else {
          detailsRefused = error;
          changed();
        }
      },
    );
  }

  function askLinks(): void {
    const ask = ++linkAsks;
    const asked = keyNow();
    deps.task(ws, asked, { kind: "links" }).then(
      (answered) => {
        if (closed || answered.answer.kind !== "links") return;
        if (links && !before(links.life, links.version, answered.life, answered.version)) return;
        links = { life: answered.life, version: answered.version, links: answered.answer.links, ask };
        if (linksRefused && linksRefused.ask < ask) linksRefused = null;
        changed();
      },
      (error: unknown) => {
        if (closed) return;
        if (!isNotRead(error)) {
          warned(error, "links");
        } else if (keyNow() !== asked) {
          askLinks();
        } else if ((links?.ask ?? 0) < ask && (linksRefused?.ask ?? 0) < ask) {
          linksRefused = { why: error, ask };
          changed();
        }
      },
    );
  }

  /** The details voided, and asked again unless an ask is out: its answer
   * is weighed against the view as it stands then. */
  function askAgain(): void {
    if (details) details = { ...details, at: null };
    if (!asking) askDetails();
  }

  /** The details carried on by `delta`, from the version they stand at. */
  function carryOn(delta: Delta, task: TaskDetails): TaskDetails {
    const head = uid === null ? undefined : heldBoard(deps.feed.view(ws))?.tasks[uid]?.head;
    const mine = delta.details.find((changes) => changes.task === uid);
    return {
      ...task,
      id: head?.id ?? task.id,
      bodyV: head?.bodyV ?? task.bodyV,
      body: mine?.body ?? task.body,
      comments: spliced(task.comments, mine?.comments),
      briefs: spliced(task.briefs, mine?.briefs),
      log: spliced(task.log, delta.log.find((tail) => tail.task === uid)),
    };
  }

  function heard(landed: Landed): void {
    if (landed.ws !== ws) return;
    switch (landed.kind) {
      case "delta": {
        const delta = landed.delta;
        const follows = details !== null && details.life === delta.life && details.at === delta.from;
        if (follows && details && uid !== null && !delta.removed.includes(uid)) {
          details = { life: delta.life, at: delta.to, task: carryOn(delta, details.task) };
          changed();
        } else {
          askAgain();
        }
        if (delta.changed.length > 0 || delta.born.length > 0 || delta.removed.length > 0) askLinks();
        return;
      }
      case "board": {
        if (heldBoard(landed.view) === null) return;
        const stands = details !== null && details.life === landed.view.life && details.at === landed.view.version;
        if (!stands) askAgain();
        askLinks();
        return;
      }
      case "withdrawn":
      case "gone":
        return;
      default: {
        const unknown: never = landed;
        deps.warn(`tasks: a landing the open task does not know — ${JSON.stringify(unknown)}`);
      }
    }
  }

  const unlisten = deps.feed.listen(heard);
  askDetails();
  askLinks();

  return {
    details: () => details?.task ?? null,
    links: () => links?.links ?? null,
    refused: () => detailsRefused ?? linksRefused?.why ?? null,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    close() {
      closed = true;
      unlisten();
      listeners.clear();
    },
  };
}
