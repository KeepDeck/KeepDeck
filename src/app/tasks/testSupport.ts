import type { Pane, Team, Workspace } from "../../domain/deck";
import type { CommandSource } from "../../domain/commands";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { details } from "../../ipc/generated/tasks/feedExamples";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { Plan } from "../../ipc/generated/tasks/Plan";
import type { PlannedAct } from "../../ipc/generated/tasks/PlannedAct";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { publishedFacts } from "../../presentation/tasks/published.test-support";
import { createBoardFeed, type BoardFeed } from "./boardFeed";
import { createBoardMemory } from "./boardMemory";
import type { BoardAccess, BoardDoors } from "./useBoardDialog";

export const pane = (id: string, team: { teamId: string; role: string; roleId?: string }): Pane => ({
  id,
  agentType: "claude",
  team: { ...team, roleId: team.roleId ?? null },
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
 * pane-5 lead; its root team keepdeck = pane-7 lead. ws-2 holds pane-9
 * alone, on its root team site. */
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
        pane("pane-7", { teamId: "team-r", role: "lead" }),
      ],
      [...TEAMS, { id: "team-r", name: "keepdeck", location: { kind: "attached", cwd: "/repo" } }],
    ),
    workspace("ws-2", "site", [pane("pane-9", { teamId: "team-s", role: "lead" })], [
      { id: "team-s", name: "site", location: { kind: "attached", cwd: "/repo" } },
    ]),
  ];
}

/** A caller identified as a pane, the way the MCP transport mints it. */
export function from(paneId: string, workspaceId = "ws-1"): CommandSource {
  return { kind: "external", client: "mcp", pane: { id: paneId, workspaceId, label: paneId } };
}

/** A caller that is no pane's: a plugin the person drives. */
export const NO_PANE: CommandSource = { kind: "plugin", pluginId: "keepdeck.voice" };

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
        : [{ task: { ...head, id: made, kind: "task", body: "", briefs: [], comments: [], log: [] }, changed: [], heldBy: null }],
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

/** A plan of `act` on task `id` of the board `feed` shows of `ws`, as the
 * task door answers it: the task alone moves or is copied, to the queue. */
export function planOf(feed: BoardFeed, ws: string, id: string, act: PlannedAct): Promise<Answered<PageAnswer>> {
  const view = feed.view(ws);
  if (!view) return new Promise(() => {});
  const plan: Plan =
    act === "copy"
      ? { act, lands: "todo", epic: null, leavesEpic: null }
      : { act, movers: [{ id, was: "todo", lands: "todo", holder: null, stops: false }], leavesEpic: null };
  return Promise.resolve({ life: view.life, version: view.version, rev: null, answer: { kind: "plan", plan } });
}

/** The boards as a surface reaches them, over a feed whose one channel the
 * test speaks on: a board is shown by publishing what the boards' machines
 * published (`feedExamples.ts`). The doors are doubled at the IPC edge and
 * every intent is kept: unless told, an intent is applied, the task door
 * answers the details the examples hold for the board on screen and a plan
 * of the task alone (`planOf`), and the board measures a field by its length. */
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
    open: () => Promise.resolve(),
    doors: {
      task: (ws, id, read) => (read.kind === "plan" ? planOf(feed, ws, id, read.act) : exampleDetails(feed, ws, id)),
      newBlockers: () => new Promise(() => {}),
      search: () => new Promise(() => {}),
      paletteSearch: doors.search ?? (() => new Promise(() => {})),
      measure: (field, text) => Promise.resolve({ kept: [...text].length, cap: caps[field], problem: null }),
      // Kept as typed: a test that pins what the board makes of a label
      // says so with a door of its own.
      measureLabel: (text) => Promise.resolve({ kept: text.trim(), problem: null }),
      status: () => Promise.resolve({ kind: "ready" }),
      restoreBackup: () => Promise.resolve(),
      startEmpty: () => Promise.resolve(),
      ...doors,
      intent: (source, actor, roster, op, guard) => {
        intents.push(op);
        return intent(source, actor, roster, op, guard);
      },
    },
    memory: createBoardMemory(feed),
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

/** The boards as a surface reaches them, not open: a feed told
 * nothing, and doors no surface may go through. */
export function boardsShut(): BoardAccess {
  const unasked = () => Promise.reject(new Error("the boards are not open"));
  const feed = createBoardFeed({ subscribe: () => Promise.resolve(), open: unasked, warn: () => {} });
  return {
    feed,
    open: () => Promise.resolve(),
    memory: createBoardMemory(feed),
    doors: { intent: unasked, task: unasked, newBlockers: unasked, search: unasked, paletteSearch: unasked, measure: unasked, measureLabel: unasked, status: unasked, restoreBackup: unasked, startEmpty: unasked },
    warn: () => {},
  };
}

export function boardNavigation(workspace: Workspace | null): import("../useGoTo").PaletteNavigation {
  return {
    facts: { workspaces: workspace ? [workspace] : [], activeId: workspace?.id ?? "", recentTeams: [], openTeamId: null, markOf: () => "idle", hideSuspended: true },
    rename: () => {}, toggle: () => {}, alert: () => {}, onGo: () => {}, onTask: () => {},
  };
}
