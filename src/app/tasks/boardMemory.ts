/**
 * What the tracker remembers for a person longer than its dialog is open:
 * one keeper for the page's life, by workspace, on no disk — a quit loses
 * it. It holds the comments being written, each by its task's uid: a key
 * may become another task's, and a draft must not go with it; and the team
 * whose board was shown last.
 */
import { EMPTY_COMPOSER, type ComposerState } from "../../presentation/tasks/composer";
import { heldBoard, type Landed } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

/** The comment being written on one task. */
export interface CommentDraft {
  /** The same object until it changes. */
  read(): ComposerState;
  /** `next` of the draft as it stands now. */
  change(next: (now: ComposerState) => ComposerState): void;
  subscribe(listener: () => void): () => void;
}

/** The team whose board a workspace showed last. */
export interface LastTeam {
  /** Null before one was shown. */
  read(): string | null;
  keep(teamId: string): void;
}

export interface BoardMemory {
  comment(ws: string, uid: string): CommentDraft;
  lastTeam(ws: string): LastTeam;
}

/** The keeper over the boards `feed` hears of: a task that left its board
 * takes its draft with it. A board turned off leaves them all. */
export function createBoardMemory(feed: Pick<BoardFeed, "listen">): BoardMemory {
  const comments = new Map<string, Map<string, ComposerState>>();
  const listeners = new Set<() => void>();
  const lastTeams = new Map<string, string>();

  /** Keeps `state`, or nothing for one with nothing in it. */
  function put(ws: string, uid: string, state: ComposerState): void {
    const drafts = comments.get(ws) ?? new Map<string, ComposerState>();
    if (state.draft === "" && state.sending === null) drafts.delete(uid);
    else drafts.set(uid, state);
    if (drafts.size === 0) comments.delete(ws);
    else comments.set(ws, drafts);
    for (const listener of [...listeners]) listener();
  }

  function goneFrom(landed: Landed): readonly string[] {
    if (landed.kind === "delta") return landed.delta.removed;
    const board = landed.kind === "board" ? heldBoard(landed.view) : null;
    return board === null ? [] : [...(comments.get(landed.ws)?.keys() ?? [])].filter((uid) => !(uid in board.tasks));
  }

  feed.listen((landed) => {
    for (const uid of goneFrom(landed)) {
      if (comments.get(landed.ws)?.has(uid)) put(landed.ws, uid, EMPTY_COMPOSER);
    }
  });

  return {
    lastTeam: (ws) => ({
      read: () => lastTeams.get(ws) ?? null,
      keep: (teamId) => void lastTeams.set(ws, teamId),
    }),
    comment(ws, uid) {
      const read = () => comments.get(ws)?.get(uid) ?? EMPTY_COMPOSER;
      return {
        read,
        change: (next) => put(ws, uid, next(read())),
        subscribe(listener) {
          listeners.add(listener);
          return () => {
            listeners.delete(listener);
          };
        },
      };
    },
  };
}
