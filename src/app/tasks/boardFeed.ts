/**
 * The boards as the page holds them. Each project has one view, folded
 * from the one channel the boards' machines publish on, and the feed also
 * holds the store as its facts say. The feed carries the wire and decides
 * nothing of a board: every view is what a machine published.
 *
 * The feed keeps the page's contracts with the publishers (task-1038):
 * - (a) A Delta lands only on the view of its own life that stands exactly
 *   at its `from`. A Delta lost, repeated or out of order is let go, and
 *   never lands on a view it was not counted from.
 * - (b) The views start empty with the page's one subscription.
 * - (c) A Board replaces the view unless its life is older. It is never
 *   dropped for its version: it is the board as it stands.
 * - (d) The page subscribes once in its life.
 * - (f) The store is read only once the boards are open.
 * - (g) A view comes from the channel alone. An open's answer never makes
 *   one: by the time it arrives, the life it names may already be shown,
 *   and gone.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import { isUnread } from "../../ipc/tasks";
import type { BoardStage } from "../../ipc/generated/tasks/BoardStage";
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Snapshot } from "../../ipc/generated/tasks/Snapshot";
import type { Store } from "../../ipc/generated/tasks/Store";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { TeamFacts } from "../../ipc/generated/tasks/TeamFacts";
import type { Unread } from "../../ipc/generated/tasks/Unread";
import { heldBoard, type BoardView, type HeldBoard, type Landed, type ViewStage } from "../../presentation/tasks/boardView";

export interface BoardFeedDeps {
  /** The one channel. Every board and the store are told all over, then
   * each change. */
  subscribe(onPublished: (message: Published) => void): Promise<void>;
  /** The board of `project` opened for the page; refused with an `Unread`. */
  open(project: string): Promise<number>;
  /** What a door threw that is no code: for the log, never for the person. */
  warn(message: string): void;
}

export interface BoardFeed {
  /** Subscribes to the channel, once in the page's life: a second call
   * gives the first one's promise. */
  start(): Promise<void>;
  /** The view of `project`'s board, or null while the channel has shown none.
   * The same object until it changes. */
  view(project: string): BoardView | null;
  /** Why the board of `project` did not open, until it opens or a Board of it
   * comes. */
  refused(project: string): Unread | null;
  /** The store as its facts last said, once the boards are open (f); null
   * before. */
  store(): Store | null;
  /** Whether the boards are open (`opened`). */
  on(): boolean;
  /** A surface shows `project`. The feed opens its board: now, or once
   * the boards are open. Returns the release. */
  watch(project: string): () => void;
  /** The boards are open, for as long as the page lives. */
  opened(): void;
  /** Called when a view, a refusal or the store changes. */
  subscribe(listener: () => void): () => void;
  /** Told everything that lands, in the channel's order. */
  listen(hearer: (landed: Landed) => void): () => void;
}

function held(snapshot: Snapshot): HeldBoard {
  return {
    rev: snapshot.rev,
    tasks: Object.fromEntries(snapshot.tasks.map((task) => [task.head.uid, task])),
    queue: snapshot.queue,
    teams: snapshot.teams,
    facts: snapshot.board,
    saving: snapshot.saving,
  };
}

function stageOf(stage: BoardStage): ViewStage {
  switch (stage.kind) {
    case "loading":
    case "forgetting":
      return { kind: stage.kind };
    case "unreadable":
      return { kind: "unreadable", fault: stage.fault };
    case "ready":
      return { kind: "ready", board: held(stage.board) };
    default: {
      const unknown: never = stage;
      throw new Error(`a board stage the page does not know: ${JSON.stringify(unknown)}`);
    }
  }
}

/** `board` carried on by `delta`. */
function carried(board: HeldBoard, delta: Delta): HeldBoard {
  const removed = new Set(delta.removed);
  const tasks: Record<string, TaskView> = {};
  for (const [uid, task] of Object.entries(board.tasks)) {
    if (!removed.has(uid)) tasks[uid] = task;
  }
  for (const task of [...delta.changed, ...delta.born]) tasks[task.head.uid] = task;
  const gone = new Set(delta.teamsGone);
  const teams: Record<string, TeamFacts> = {};
  for (const [team, facts] of Object.entries(board.teams)) {
    if (!gone.has(team)) teams[team] = facts;
  }
  Object.assign(teams, delta.teams);
  return { rev: delta.rev, tasks, queue: delta.queue ?? board.queue, teams, facts: board.facts, saving: delta.saving ?? board.saving };
}

export function createBoardFeed(deps: BoardFeedDeps): BoardFeed {
  const views = new Map<string, BoardView>();
  const refusals = new Map<string, Unread>();
  let store: Store | null = null;
  let on = false;
  /** How many surfaces show each project. */
  const watched = new Map<string, number>();
  /** The open last made for each project: only its answer counts. */
  const opening = new Map<string, number>();
  let opens = 0;
  let started: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  const hearers = new Set<(landed: Landed) => void>();

  const changed = () => {
    for (const listener of [...listeners]) listener();
  };
  const tell = (landed: Landed) => {
    for (const hearer of [...hearers]) hearer(landed);
  };

  function open(project: string): void {
    const made = ++opens;
    opening.set(project, made);
    deps.open(project).then(
      () => {
        if (opening.get(project) === made && refusals.delete(project)) changed();
      },
      (error: unknown) => {
        if (opening.get(project) !== made) return;
        if (isUnread(error)) {
          refusals.set(project, error);
          changed();
        } else {
          deps.warn(`tasks: the board of ${project} did not open — ${errorMessage(error)}`);
        }
      },
    );
  }

  function receive(message: Published): void {
    switch (message.kind) {
      case "board": {
        const was = views.get(message.project);
        if (was && message.life < was.life) return;
        const view: BoardView = { project: message.project, life: message.life, version: message.version, stage: stageOf(message.stage) };
        views.set(message.project, view);
        refusals.delete(message.project);
        tell({ kind: "board", project: message.project, view });
        changed();
        return;
      }
      case "delta": {
        const was = views.get(message.project);
        if (!was || was.life !== message.life || was.version !== message.from) return;
        const board = heldBoard(was);
        if (!board) return;
        const stage: ViewStage = { kind: "ready", board: carried(board, message) };
        views.set(message.project, { ...was, version: message.to, stage });
        tell({ kind: "delta", project: message.project, delta: message });
        changed();
        return;
      }
      case "withdrawn":
        tell({ kind: "withdrawn", project: message.project, life: message.life, notices: message.notices });
        return;
      case "gone": {
        const was = views.get(message.project);
        if (was && was.life <= message.life) {
          views.delete(message.project);
          changed();
        }
        tell({ kind: "gone", project: message.project, life: message.life });
        return;
      }
      case "store":
        store = message.store;
        if (on) changed();
        return;
      default: {
        const unknown: never = message;
        deps.warn(`tasks: a message the page does not know — ${JSON.stringify(unknown)}`);
      }
    }
  }

  return {
    start() {
      if (started === null) started = deps.subscribe(receive);
      return started;
    },
    view: (project) => views.get(project) ?? null,
    refused: (project) => refusals.get(project) ?? null,
    store: () => (on ? store : null),
    on: () => on,
    watch(project) {
      const surfaces = watched.get(project) ?? 0;
      watched.set(project, surfaces + 1);
      if (surfaces === 0 && on) open(project);
      let watching = true;
      return () => {
        if (!watching) return;
        watching = false;
        const left = (watched.get(project) ?? 1) - 1;
        if (left > 0) watched.set(project, left);
        else watched.delete(project);
      };
    },
    opened() {
      if (on) return;
      on = true;
      for (const project of watched.keys()) open(project);
      changed();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    listen(hearer) {
      hearers.add(hearer);
      return () => {
        hearers.delete(hearer);
      };
    },
  };
}
