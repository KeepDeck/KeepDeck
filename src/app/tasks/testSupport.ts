import type { Pane, Team, Workspace } from "../../domain/deck";
import type { CommandSource } from "../../domain/commands";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { decodeBoard, encodeBoard, type TaskLanding } from "../../domain/tasks";
import { mintSequence } from "../../domain/tasks/testSupport";
import { decodeFaultText } from "./refusalText";
import { WriteForgotten, type TasksStorePort } from "./tasksService";
import { details } from "../../ipc/generated/tasks/feedExamples";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { publishedFacts } from "../../presentation/tasks/published.test-support";
import { createBoardFeed, type BoardFeed } from "./boardFeed";
import type { BoardAccess, BoardDoors } from "./useBoardDialog";

/** A store in memory, with the writes and drops it saw in order. It keeps
 * each board as the JSON a file would hold, read through the codec — so a
 * test can put any bytes "on disk", a broken board included. */
export function fakeStore(initial: Record<string, string> = {}) {
  const files = new Map(Object.entries(initial));
  const writes: { workspaceId: string; json: string }[] = [];
  /** Every call that touched the disk, in order. */
  const calls: ("write" | "drop")[] = [];
  let failNext: string | null = null;
  /** The next write meets the lifecycle's fence: its workspace forgotten. */
  let forgottenNext = false;
  let refusal: string | null = null;
  /** A write whose bytes land at once but whose answer waits. */
  let holdNext: Promise<void> | null = null;
  /** A drop that removes the file at once but whose answer waits. */
  let holdDrop: Promise<void> | null = null;
  const mint = mintSequence("uid-read-");
  /** Each write's change number, every task it carried taking it. */
  const revs = new Map<string, { board: number; tasks: Map<string, TaskLanding> }>();
  const port: TasksStorePort = {
    read: async ({ workspaceId }) => {
      const json = files.get(workspaceId);
      if (json === undefined) return { kind: "none" };
      const decoded = decodeBoard(json, mint);
      return decoded.ok ? { kind: "board", board: decoded.board } : { kind: "unreadable", error: decodeFaultText(decoded.fault) };
    },
    write: async ({ workspaceId, board }) => {
      if (forgottenNext) {
        forgottenNext = false;
        throw new WriteForgotten("what this change was for is closed");
      }
      if (failNext !== null) {
        const why = failNext;
        failNext = null;
        throw new Error(why);
      }
      const json = encodeBoard(board);
      const before = files.get(workspaceId);
      const was = before === undefined ? null : decodeBoard(before, mint);
      const held = revs.get(workspaceId) ?? { board: 0, tasks: new Map<string, TaskLanding>() };
      held.board += 1;
      const rev = held.board;
      for (const task of board.tasks) {
        const old = was?.ok ? was.board.tasks.find((t) => t.uid === task.uid) : undefined;
        if (old && JSON.stringify(old) === JSON.stringify(task)) continue;
        // What was on the file before any write here landed before rev 1.
        const landed = held.tasks.get(task.uid);
        const grown = (prev: readonly number[], length: number) => [...prev, ...new Array<number>(length - prev.length).fill(rev)];
        held.tasks.set(task.uid, {
          created: landed?.created ?? (old ? 0 : rev),
          rev,
          comments: grown(landed?.comments ?? new Array<number>(old?.comments.length ?? 0).fill(0), task.comments.length),
          log: grown(landed?.log ?? new Array<number>(old?.log.length ?? 0).fill(0), task.log.length),
        });
      }
      revs.set(workspaceId, held);
      writes.push({ workspaceId, json });
      calls.push("write");
      files.set(workspaceId, json);
      if (holdNext !== null) {
        const held = holdNext;
        holdNext = null;
        await held;
      }
    },
    drop: async ({ workspaceId }) => {
      calls.push("drop");
      files.delete(workspaceId);
      if (holdDrop !== null) {
        const held = holdDrop;
        holdDrop = null;
        await held;
      }
    },
    writeRefusal: () => refusal,
    // A word match over titles, briefs and comments of the board as written.
    search: async ({ workspaceId, query, limit }) => {
      const json = files.get(workspaceId);
      const decoded = json === undefined ? null : decodeBoard(json, mint);
      if (!decoded?.ok) return [];
      const q = query.toLowerCase();
      return decoded.board.tasks
        .flatMap((t) => [
          ...(`${t.title}\n${t.body}`.toLowerCase().includes(q) ? [{ uid: t.uid, comment: null, snippet: `[${query}]` }] : []),
          ...t.comments.filter((c) => c.body.toLowerCase().includes(q)).map((c) => ({ uid: t.uid, comment: c.n, snippet: `[${query}]` })),
        ])
        .slice(0, limit);
    },
    revisions: (workspaceId) => revs.get(workspaceId) ?? null,
    recovery: () => null,
    restore: async () => {},
  };
  return {
    port,
    files,
    writes,
    calls,
    failNextWrite(why: string) {
      failNext = why;
    },
    /** The next write is refused as forgotten by the lifecycle. */
    forgetNextWrite() {
      forgottenNext = true;
    },
    /** From now on nothing can be written, for `why` (null: writes again). */
    refuseWrites(why: string | null) {
      refusal = why;
    },
    /** The next write's bytes land, but its answer waits for the release. */
    holdNextWrite(): () => void {
      let release!: () => void;
      holdNext = new Promise<void>((resolve) => {
        release = resolve;
      });
      return release;
    },
    /** The next drop removes the file, but its answer waits for the release. */
    holdNextDrop(): () => void {
      let release!: () => void;
      holdDrop = new Promise<void>((resolve) => {
        release = resolve;
      });
      return release;
    },
  };
}

export const pane = (id: string, team?: { teamId: string; role: string }): Pane => ({
  id,
  agentType: "claude",
  ...(team && { team }),
});

export const workspace = (id: string, name: string, panes: Pane[], teams?: Team[]): Workspace =>
  ({
    id,
    instance: createWorkspaceInstance(),
    name,
    cwd: "/repo",
    worktreeBaseDir: null,
    panes,
    ...(teams && { teams }),
  });

export const TEAMS: Team[] = [
  { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/.wt/api" } },
  { id: "team-2", name: "web", location: { kind: "attached", cwd: "/repo/.wt/web" } },
];

/** ws-1: team api = pane-1 lead, pane-2 impl-1, pane-3 impl-2; team web =
 * pane-5 lead; pane-7 on no team. ws-2 holds pane-9 alone. */
export function teamedWorkspaces(): Workspace[] {
  return [
    workspace(
      "ws-1",
      "keepdeck",
      [
        pane("pane-1", { teamId: "team-1", role: "lead" }),
        pane("pane-2", { teamId: "team-1", role: "impl-1" }),
        pane("pane-3", { teamId: "team-1", role: "impl-2" }),
        pane("pane-5", { teamId: "team-2", role: "lead" }),
        pane("pane-7"),
      ],
      TEAMS,
    ),
    workspace("ws-2", "site", [pane("pane-9")]),
  ];
}

/** A caller identified as a pane, the way the MCP transport mints it. */
export function from(paneId: string, workspaceId = "ws-1"): CommandSource {
  return { kind: "external", client: "mcp", pane: { id: paneId, workspaceId, label: paneId } };
}

/** A caller that is no pane's: the person's palette or a hotkey. */
export const NO_PANE: CommandSource = { kind: "host" };

/** An intent's answer: applied, the task it made or touched built from
 * `like`'s view under the key `made`. */
export function appliedAs(made: string | null, like: TaskView | null = null): Asked {
  const head = like?.head;
  return {
    kind: "applied",
    rev: 1,
    storeRev: 1,
    unsaved: null,
    retrying: true,
    tasks:
      made === null || head === undefined
        ? []
        : [{ task: { ...head, id: made, body: "", briefs: [], comments: [], log: [] }, changed: [], heldBy: null }],
    notCarried: [],
  };
}

/** What the boards' examples hold of task `id` on the board `feed` shows of
 * `ws`, as the task door answers it; never answered for a task they hold
 * no read of. */
export function exampleDetails(feed: BoardFeed, ws: string, id: string): Promise<Answered<PageAnswer>> {
  const view = feed.view(ws);
  const found = view && details.find((one) => one.life === view.life && one.version === view.version && one.task.id === id);
  if (!view || !found) return new Promise(() => {});
  return Promise.resolve({ life: view.life, version: view.version, rev: null, answer: { kind: "details", task: found.task } });
}

/** The boards as a surface reaches them, over a feed whose one channel the
 * test speaks on: a board is shown by publishing what the boards' machines
 * published (`feedExamples.ts`). The doors are doubled at the IPC edge and
 * every intent is kept: unless told, an intent is applied, the task door
 * answers the details the examples hold for the board on screen, and the
 * board measures a field by its length. */
export function boardRig(doors: Partial<BoardDoors> = {}) {
  let send: ((message: Published) => void) | null = null;
  const warned: string[] = [];
  const intents: Op[] = [];
  const feed = createBoardFeed({
    subscribe: (onPublished) => {
      send = onPublished;
      return Promise.resolve();
    },
    open: () => Promise.resolve(1),
    warn: (message) => warned.push(message),
  });
  void feed.start();
  const caps = publishedFacts().caps;
  const intent = doors.intent ?? (() => Promise.resolve(appliedAs(null)));
  const access: BoardAccess = {
    feed,
    doors: {
      task: (ws, id) => exampleDetails(feed, ws, id),
      measure: (field, text) => Promise.resolve({ kept: [...text].length, cap: caps[field], problem: null }),
      // Kept as typed: a test that pins what the board makes of a label
      // says so with a door of its own.
      measureLabel: (text) => Promise.resolve({ kept: text.trim(), problem: null }),
      status: () => Promise.resolve({ kind: "ready" }),
      restoreBackup: () => Promise.resolve(),
      startEmpty: () => Promise.resolve(),
      ...doors,
      intent: (source, actor, roster, op) => {
        intents.push(op);
        return intent(source, actor, roster, op);
      },
    },
    warn: (message) => warned.push(message),
  };
  return {
    access,
    feed,
    intents,
    warned,
    /** What the boards' machines publish, heard on the page's channel. */
    publish(message: Published) {
      send?.(message);
    },
  };
}

/** The boards as a surface reaches them, with the boards off: a feed told
 * nothing, and doors no surface may go through. */
export function boardsOff(): BoardAccess {
  const unasked = () => Promise.reject(new Error("the boards are off"));
  return {
    feed: createBoardFeed({ subscribe: () => Promise.resolve(), open: unasked, warn: () => {} }),
    doors: { intent: unasked, task: unasked, measure: unasked, measureLabel: unasked, status: unasked, restoreBackup: unasked, startEmpty: unasked },
    warn: () => {},
  };
}
