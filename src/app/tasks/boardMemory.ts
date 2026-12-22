/**
 * What the tracker remembers for a person longer than its dialog is open:
 * one keeper for the page's life, by workspace, on no disk — a quit loses
 * it. It holds the comments being written, each by its task's uid: a key
 * may become another task's, and a draft must not go with it; the task being
 * written in the form; the team whose board was shown last; the place left
 * for an agent's pane; the task the list by parent starts at; and the way back
 * through the tasks opened, with where each was left.
 */
import { EMPTY_COMPOSER, type ComposerState } from "../../presentation/tasks/composer";
import { heldBoard, type Landed } from "../../presentation/tasks/boardView";
import type { TaskDraft } from "../../presentation/tasks/formDraft";
import type { BoardPlace } from "../../presentation/tasks/dialogState";
import type { TeamChoice } from "../../presentation/tasks/teamOnScreen";
import type { TaskPlace, Trail } from "../../presentation/tasks/trail";
import type { TreeTop } from "../../presentation/tasks/treeView";
import type { BoardFeed } from "./boardFeed";
import { createOneSend, type OneSend } from "./oneSend";

/** The comment being written on one task. */
export interface CommentDraft {
  /** The same object until it changes. */
  read(): ComposerState;
  /** `next` of the draft as it stands now. */
  change(next: (now: ComposerState) => ComposerState): void;
  subscribe(listener: () => void): () => void;
}

/** The new task being written in a workspace: one, whatever its team. It is
 * sent one at a time, as it is kept: a dialog closed and opened again under
 * a slow answer finds it still on its way. */
export interface NewTaskDraft extends OneSend {
  /** The same object until it changes; null for none. */
  read(): TaskDraft | null;
  /** `next` of the draft as it stands now. */
  change(next: (now: TaskDraft | null) => TaskDraft | null): void;
  subscribe(listener: () => void): () => void;
}

/** Whose tasks a workspace's board showed last. */
export interface LastTeam {
  /** Null before any were shown. */
  read(): TeamChoice | null;
  keep(shown: TeamChoice): void;
}

/** The place a workspace's board was left at for an agent's pane, until the
 * board is opened again, whichever way. */
export interface LeftPlace {
  read(): BoardPlace | null;
  keep(place: BoardPlace): void;
  forget(): void;
}

/** The way through the tasks opened on a workspace's board (`trail.ts`). */
export interface KeptTrail {
  /** Null before any was. */
  read(): Trail | null;
  keep(trail: Trail): void;
}

/** The task a workspace's list by parent starts at (`treeView.ts`). */
export interface KeptTreeTop {
  /** Null for a list that shows all. */
  read(): TreeTop | null;
  keep(top: TreeTop | null): void;
}

/** Where each task of a workspace was left, by its uid: its card and its list
 * tell it all the while, each in its own part, so that leaving, whichever
 * way, has nothing to do. */
export interface TaskPlaces {
  read(uid: string): TaskPlace | null;
  keep(uid: string, part: Partial<TaskPlace>): void;
}

export interface BoardMemory {
  comment(ws: string, uid: string): CommentDraft;
  newTask(ws: string): NewTaskDraft;
  lastTeam(ws: string): LastTeam;
  leftPlace(ws: string): LeftPlace;
  trail(ws: string): KeptTrail;
  treeTop(ws: string): KeptTreeTop;
  places(ws: string): TaskPlaces;
}

/** The keeper over the boards `feed` hears of: a task that left its board
 * takes its draft and its place with it. A board turned off leaves them all. */
export function createBoardMemory(feed: Pick<BoardFeed, "listen">): BoardMemory {
  const comments = new Map<string, Map<string, ComposerState>>();
  const newTasks = new Map<string, TaskDraft>();
  const newTaskSends = new Map<string, OneSend>();
  const listeners = new Set<() => void>();
  const tell = () => {
    for (const listener of [...listeners]) listener();
  };
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
  const lastTeams = new Map<string, TeamChoice>();
  const leftPlaces = new Map<string, BoardPlace>();
  const trails = new Map<string, Trail>();
  const treeTops = new Map<string, TreeTop | null>();
  const places = new Map<string, Map<string, TaskPlace>>();

  /** Keeps `state`, or nothing for one with nothing in it. */
  function put(ws: string, uid: string, state: ComposerState): void {
    const drafts = comments.get(ws) ?? new Map<string, ComposerState>();
    if (state.draft === "" && state.sending === null) drafts.delete(uid);
    else drafts.set(uid, state);
    if (drafts.size === 0) comments.delete(ws);
    else comments.set(ws, drafts);
    tell();
  }

  function goneFrom(landed: Landed): readonly string[] {
    if (landed.kind === "delta") return landed.delta.removed;
    const board = landed.kind === "board" ? heldBoard(landed.view) : null;
    if (board === null) return [];
    const held = new Set([comments, places].flatMap((kept) => [...(kept.get(landed.ws)?.keys() ?? [])]));
    return [...held].filter((uid) => !(uid in board.tasks));
  }

  feed.listen((landed) => {
    for (const uid of goneFrom(landed)) {
      places.get(landed.ws)?.delete(uid);
      if (comments.get(landed.ws)?.has(uid)) put(landed.ws, uid, EMPTY_COMPOSER);
    }
  });

  return {
    lastTeam: (ws) => ({
      read: () => lastTeams.get(ws) ?? null,
      keep: (shown) => void lastTeams.set(ws, shown),
    }),
    leftPlace: (ws) => ({
      read: () => leftPlaces.get(ws) ?? null,
      keep: (place) => void leftPlaces.set(ws, place),
      forget: () => void leftPlaces.delete(ws),
    }),
    trail: (ws) => ({
      read: () => trails.get(ws) ?? null,
      keep: (trail) => void trails.set(ws, trail),
    }),
    treeTop: (ws) => ({
      read: () => treeTops.get(ws) ?? null,
      keep: (top) => void treeTops.set(ws, top),
    }),
    places: (ws) => ({
      read: (uid) => places.get(ws)?.get(uid) ?? null,
      keep(uid, part) {
        const of = places.get(ws) ?? new Map<string, TaskPlace>();
        of.set(uid, { ...(of.get(uid) ?? { card: null, list: null, mentions: null }), ...part });
        places.set(ws, of);
      },
    }),
    comment(ws, uid) {
      const read = () => comments.get(ws)?.get(uid) ?? EMPTY_COMPOSER;
      return {
        read,
        change: (next) => put(ws, uid, next(read())),
        subscribe,
      };
    },
    newTask(ws) {
      const read = () => newTasks.get(ws) ?? null;
      const one = newTaskSends.get(ws) ?? createOneSend(tell);
      newTaskSends.set(ws, one);
      return {
        ...one,
        read,
        change(next) {
          const draft = next(read());
          if (draft === null) newTasks.delete(ws);
          else newTasks.set(ws, draft);
          tell();
        },
        subscribe,
      };
    },
  };
}
