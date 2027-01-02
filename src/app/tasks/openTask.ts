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
 * changes tasks and on every held Board, and the newest answer wins. So
 * have the candidates of a picker and the plan of an act, asked only while
 * that picker, or its confirm, is up.
 *
 * Where the task is mentioned is read from every text of the board, so it is
 * asked for only when it is wanted (`readMentions`), not on a Delta. The
 * answer of the newest ask wins, and stays until another comes.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import { isNotRead } from "../../ipc/tasks";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { Plan } from "../../ipc/generated/tasks/Plan";
import type { PlannedAct } from "../../ipc/generated/tasks/PlannedAct";
import type { Pick as PickerAsk } from "../../ipc/generated/tasks/Pick";
import type { Tail } from "../../ipc/generated/tasks/Tail";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import { heldBoard, type Landed } from "../../presentation/tasks/boardView";
import type { MentionsAnswer, MentionsRead } from "../../presentation/tasks/linksView";
import type { OpenRead, TaskPick } from "../../presentation/tasks/taskDetailView";
import type { BoardFeed } from "./boardFeed";

/** What the board is asked for each picker of the task. */
const PICKERS: Record<TaskPick, PickerAsk> = {
  "blocked-by": { kind: "blockers", value: "blocked-by" },
  blocks: { kind: "blockers", value: "blocks" },
  subtask: { kind: "epic-tasks" },
  parent: { kind: "parents" },
};

export interface OpenTaskDeps {
  feed: Pick<BoardFeed, "view" | "listen">;
  /** What the page reads of the task `id` on the board of `project`; refused
   * with a `NotRead`. */
  task(project: string, id: string, read: PageRead): Promise<Answered<PageAnswer>>;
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
  /** The pickers that are up: what each may take is asked now, and again as
   * the links are, until it is named no more. */
  pickFor(picks: readonly TaskPick[]): void;
  /** What each of them may take and what not, as the newest answer for it
   * says. The same object until an answer changes it, or a picker goes. */
  candidates(): OpenRead["candidates"];
  /** The act whose confirm is up, or none: what it would do is asked now,
   * and again as the links are, until another is named. */
  planFor(act: PlannedAct | null): void;
  /** What that act would do, as the newest answer says; null before the
   * first. */
  plan(): Plan | null;
  /** Reads where the task is mentioned, now. */
  readMentions(): void;
  /** Where it is, as the newest answer says, or why the first was not given;
   * null before either. */
  mentions(): MentionsRead | null;
  /** Why the board would not be read for the task: the details' last
   * refusal until they are read, else the links' until newer links are.
   * A refusal under a key the task has since left is asked again under the
   * key it has now, not said. */
  refused(): NotRead | null;
  /** Called when the details, the links, the pickers' candidates, the plan,
   * the mentions or the refusal change. */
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

/** `known`: where the task was mentioned when that was last read, if it was. */
export function openTask(deps: OpenTaskDeps, project: string, id: string, known: MentionsAnswer | null = null): OpenTask {
  let key = id;
  /** The task followed: the one the view holds under `id` when it is
   * opened, else the one the first answer names. */
  let uid: string | null = Object.values(heldBoard(deps.feed.view(project))?.tasks ?? {}).find((task) => task.head.id === id)?.head.uid ?? null;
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
  /** One entry per opening. A late reply cannot supply the next opening
   * of the same picker, even before its first answer arrives. */
  const wanted = new Map<TaskPick, { latest?: { life: number; version: number } }>();
  let candidates: OpenRead["candidates"] = {};
  /** The act whose confirm is up, and the newest plan of it taken. */
  let planned: PlannedAct | null = null;
  let plan: { life: number; version: number; plan: Plan } | null = null;
  let mentions: MentionsRead | null = known;
  let mentionAsks = 0;
  /** The ask that brought the answer; a failure is none. */
  let mentionsOf = 0;
  /** The newest ask that failed. */
  let mentionsFailed = 0;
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
    const task = uid === null ? undefined : heldBoard(deps.feed.view(project))?.tasks[uid];
    if (task) key = task.head.id;
    return key;
  }

  /** What a door threw that is no code, for the log. */
  function warned(error: unknown, what: string): void {
    deps.warn(`tasks: the ${what} of ${key} on ${project} were not read — ${errorMessage(error)}`);
  }

  function askDetails(): void {
    asking = true;
    const asked = keyNow();
    deps.task(project, asked, { kind: "details" }).then(
      (answered) => {
        if (closed) return;
        asking = false;
        if (answered.answer.kind !== "details") return;
        // Whatever state it was read at, it names the task followed.
        uid = answered.answer.task.uid;
        const view = deps.feed.view(project);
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

  /** The candidates of `picks`, asked under `asked`. One not answered is said
   * so while there is no answer from before; it is asked again with the next
   * change of the board. */
  function askCandidates(asked: string, picks: Iterable<TaskPick>): void {
    for (const name of picks) {
      const opening = wanted.get(name);
      if (!opening) continue;
      deps.task(project, asked, { kind: "candidates", pick: PICKERS[name] }).then(
        (answered) => {
          if (closed || wanted.get(name) !== opening || answered.answer.kind !== "candidates") return;
          const was = opening.latest;
          if (was && !before(was.life, was.version, answered.life, answered.version)) return;
          opening.latest = { life: answered.life, version: answered.version };
          candidates = { ...candidates, [name]: answered.answer.candidates };
          changed();
        },
        (error: unknown) => {
          if (closed || wanted.get(name) !== opening) return;
          if (!isNotRead(error)) warned(error, "candidates");
          if (opening.latest) return;
          candidates = { ...candidates, [name]: "failed" };
          changed();
        },
      );
    }
  }

  /** What the act whose confirm is up would do, asked under `asked`. A
   * refusal says nothing of its own, as a picker's. */
  function askPlan(asked: string): void {
    if (planned === null) return;
    deps.task(project, asked, { kind: "plan", act: planned }).then(
      (answered) => {
        // Of an act no longer asked about, the plan is not wanted.
        if (closed || answered.answer.kind !== "plan" || answered.answer.plan.act !== planned) return;
        if (plan && !before(plan.life, plan.version, answered.life, answered.version)) return;
        plan = { life: answered.life, version: answered.version, plan: answered.answer.plan };
        changed();
      },
      (error: unknown) => {
        if (!closed && !isNotRead(error)) warned(error, "plan");
      },
    );
  }

  function askLinks(): void {
    const ask = ++linkAsks;
    const asked = keyNow();
    askCandidates(asked, wanted.keys());
    askPlan(asked);
    deps.task(project, asked, { kind: "links" }).then(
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

  /** A failure is said until there is an answer, and never in place of one. */
  function readMentions(): void {
    const ask = ++mentionAsks;
    const asked = keyNow();
    deps.task(project, asked, { kind: "mentions" }).then(
      (answered) => {
        if (closed || answered.answer.kind !== "mentions" || ask < mentionsOf) return;
        mentionsOf = ask;
        mentions = { kind: "read", mentions: answered.answer.mentions };
        changed();
      },
      (error: unknown) => {
        if (closed) return;
        const why = isNotRead(error) ? error : null;
        if (why === null) warned(error, "mentions");
        else if (keyNow() !== asked) return readMentions();
        if (mentions?.kind === "read" || ask < mentionsFailed) return;
        mentionsFailed = ask;
        mentions = { kind: "failed", why };
        changed();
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
    const head = uid === null ? undefined : heldBoard(deps.feed.view(project))?.tasks[uid]?.head;
    const mine = delta.details.find((changes) => changes.task === uid);
    return {
      ...task,
      id: head?.id ?? task.id,
      bodyV: head?.bodyV ?? task.bodyV,
      body: mine?.body ?? task.body,
      comments: spliced(task.comments, mine?.comments),
      briefs: spliced(task.briefs, mine?.briefs),
      log: spliced(task.log, delta.log.find((tail) => tail.task === uid)),
      // Told whole with any change of the details, and only then.
      handIn: mine ? mine.handIn : task.handIn,
    };
  }

  function heard(landed: Landed): void {
    if (landed.project !== project) return;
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
    pickFor(picks) {
      const opened = picks.filter((name) => !wanted.has(name));
      for (const name of wanted.keys()) {
        if (picks.includes(name)) continue;
        wanted.delete(name);
        candidates = { ...candidates, [name]: undefined };
      }
      for (const name of opened) wanted.set(name, {});
      askCandidates(keyNow(), opened);
    },
    candidates: () => candidates,
    planFor(act) {
      if (act === planned) return;
      planned = act;
      plan = null;
      askPlan(keyNow());
    },
    plan: () => plan?.plan ?? null,
    readMentions,
    mentions: () => mentions,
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
