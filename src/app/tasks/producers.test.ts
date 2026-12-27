import { beforeEach, describe, expect, it, vi } from "vitest";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import type { News } from "../../ipc/generated/tasks/News";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Weight } from "../../ipc/generated/tasks/Weight";
import { announcementsOf } from "../../presentation/tasks/announcements";
import type { Landed } from "../../presentation/tasks/boardView";
import { heldAt } from "../../presentation/tasks/published.test-support";
import { announceLanded } from "./producers";
import { teamedWorkspaces } from "./testSupport";

vi.mock("../notificationCenter", () => ({ notify: vi.fn() }));
import { notify } from "../notificationCenter";

// What is said of what lands is presentation's, tested beside it
// (announcements.test.ts); this pins how it reaches the center.

const workspaces = teamedWorkspaces();
const deps = { workspaces: () => workspaces };

/** Life 3's move of task-1 to in progress, as the channel heard it. */
const moved = heard.find((message): message is Extract<Published, { kind: "delta" }> => message.kind === "delta" && message.life === 3 && message.to === 6);
if (!moved) throw new Error("the examples hold a move of life 3");
const NEWS = (step: MoveKind, weight: Weight): News => ({ task: "uid-1", by: { kind: "role", address: "impl-1" }, what: { kind: "moved", step }, weight });
const landed: Landed = { kind: "delta", ws: "ws-1", delta: { ...moved, news: [NEWS("start", "history"), NEWS("block", "urgent")] } };
const board = heldAt(3, 6).board;

describe("announceLanded", () => {
  beforeEach(() => vi.mocked(notify).mockReset());

  it("tells the center each announcement, on its workspace's lifetime, in its task's slot, the teams named as the deck names them", () => {
    announceLanded(landed, board, deps);
    const said = announcementsOf(landed, board, (teamId) => (teamId === "team-1" ? "api" : "web"));
    expect(said.map((one) => one.weight)).toEqual(["history", "urgent"]);
    expect(vi.mocked(notify).mock.calls.map(([notification]) => notification)).toEqual(
      said.map((one) => ({
        ...one.words.banner,
        task: one.words.line,
        severity: one.severity,
        weight: one.weight,
        source: { type: "tasks", workspace: { id: "ws-1", instance: workspaces[0].instance }, taskId: one.taskId },
        tag: one.slot,
      })),
    );
  });

  it("delivers a release to history with the previous team's role and a link to the project task", () => {
    const release: News = { task: "uid-site", by: { kind: "role", address: "lead", teamId: "team-2" }, what: { kind: "released" }, weight: "history" };
    announceLanded({ ...landed, delta: { ...landed.delta, news: [release] } }, board, deps);
    expect(notify).toHaveBeenCalledWith(expect.objectContaining({
      weight: "history",
      tag: "tasks:ws-1:uid-site:history",
      task: expect.objectContaining({ team: "No team", who: "lead · web" }),
      source: expect.objectContaining({ taskId: "task-3" }),
    }));
  });

  it("says nothing of a workspace the deck no longer has: there is no board to open on a click", () => {
    announceLanded({ ...landed, ws: "ws-gone" }, board, deps);
    expect(notify).not.toHaveBeenCalled();
  });
});
