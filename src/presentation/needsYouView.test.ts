import { describe, expect, it } from "vitest";
import { team, teamedWorkspace, workspace } from "../domain/deck/reducer.testSupport";
import type { Workspace } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import {
  bellTrigger,
  needsYouAge,
  needsYouRows,
  type NeedsYouRow,
} from "./needsYouView";
import type { HeldBoard } from "./tasks/boardView";
import { heldAt, LAST_LIFE } from "./tasks/published.test-support";

const MIN = 60_000;
const NOW = 100 * MIN;
const AGENTS = [{ id: "claude", label: "Claude" }];

const waiting = (minsAgo: number): PaneActivity => ({
  state: "waiting",
  since: NOW - minsAgo * MIN,
  reason: "permission",
});
const failed = (minsAgo: number): PaneActivity => ({
  state: "failed",
  at: NOW - minsAgo * MIN,
  error: "rate_limit",
});

const TEAM: Workspace = teamedWorkspace("ws-a", ["p1", "p2", "p3", "p4"]);
const LOOSE: Workspace = {
  ...workspace("ws-b", []),
  teams: [team("t-b")],
  panes: [
    { id: "p5", agentType: "claude", name: "scout", team: { roleId: null, teamId: "t-b", role: "lead" } },
    { id: "p6", agentType: "claude", idle: { reason: "suspended", at: "x" }, team: { roleId: null, teamId: "t-b", role: "impl-1" } },
  ],
};

const rows = (activities: Record<string, PaneActivity>, boards: Record<string, HeldBoard> = {}) =>
  needsYouRows([TEAM, LOOSE], new Map(Object.entries(activities)), AGENTS, (ws) => boards[ws] ?? null);

describe("needsYouRows", () => {
  it("lists only waiting and failed agents, across every workspace", () => {
    const found = rows({
      p1: { state: "working", since: NOW },
      p2: { state: "done", at: NOW, interrupted: false },
      p3: waiting(2),
      p5: failed(1),
    });
    expect(found.map((r) => r.paneId)).toEqual(["p5", "p3"]);
  });

  it("puts failed first, then the longest-blocked first within a tone", () => {
    const found = rows({ p1: waiting(1), p2: failed(1), p3: waiting(9), p4: failed(5) });
    expect(found.map((r) => r.paneId)).toEqual(["p4", "p2", "p3", "p1"]);
  });

  it("skips an idle pane whatever its last activity said", () => {
    expect(rows({ p6: waiting(3) })).toEqual([]);
  });

  it("names the agent, where it is, why and for how long", () => {
    const [teamed] = rows({ p3: waiting(4) });
    expect(teamed).toEqual({
      wsId: "ws-a",
      paneId: "p3",
      tone: "waiting",
      title: "Claude 3",
      about: "ws-a · team-1 · p3",
      tip: null,
      label: "Needs approval",
      since: NOW - 4 * MIN,
    } satisfies NeedsYouRow);
    expect(needsYouAge(teamed, NOW)).toBe("4m");
    const [loose] = rows({ p5: failed(0) });
    expect(loose).toMatchObject({ title: "scout", about: "ws-b · t-b · lead", tone: "failed" });
    expect(needsYouAge(loose, NOW)).toBe("now");
  });
});

describe("the task a blocked agent is on", () => {
  const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
  /** The board with these tasks under way in `role`'s hands. */
  const heldBy = (role: string, ids: readonly string[]): HeldBoard => ({
    ...board,
    tasks: Object.fromEntries(
      Object.entries(board.tasks).map(([uid, task]) => {
        const held = ids.includes(task.head.id);
        return [uid, { ...task, head: { ...task.head, teamId: "team-1", assignee: held ? role : null, status: held ? "in-progress" : task.head.status } }] as const;
      }),
    ),
  });

  it("stands before the place, with how many more, and by its title in the tip", () => {
    const [one] = rows({ p3: waiting(1) }, { "ws-a": heldBy("p3", ["task-2"]) });
    expect(one.about).toBe("task-2 · ws-a · team-1 · p3");
    expect(one.tip).toEqual([expect.stringMatching(/^task-2 · In progress · ./)]);
    const [several] = rows({ p3: waiting(1) }, { "ws-a": heldBy("p3", ["task-2", "task-5"]) });
    expect(several.about).toMatch(/^task-\d \+1 · ws-a · team-1 · p3$/);
    expect(several.tip).toHaveLength(2);
  });

  it("is not named with none under way, with the board not held, nor from another workspace's board", () => {
    const boards = { "ws-a": heldBy("p3", ["task-2"]) };
    expect(rows({ p1: waiting(1) }, boards)[0]).toMatchObject({ about: "ws-a · team-1 · p1", tip: null });
    expect(rows({ p5: failed(1) }, boards)[0]).toMatchObject({ about: "ws-b · t-b · lead", tip: null });
    expect(rows({ p3: waiting(1) }, { "ws-b": boards["ws-a"] })[0]).toMatchObject({ about: "ws-a · team-1 · p3", tip: null });
  });
});

describe("bellTrigger", () => {
  it("counts unread notifications, capped for the badge, and names itself", () => {
    expect(bellTrigger(0)).toEqual({ badge: null, label: "Notifications" });
    expect(bellTrigger(3)).toEqual({ badge: "3", label: "Notifications (3 unread)" });
    expect(bellTrigger(120)).toMatchObject({ badge: "99+" });
  });
});
