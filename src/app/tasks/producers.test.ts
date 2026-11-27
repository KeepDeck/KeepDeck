import { beforeEach, describe, expect, it, vi } from "vitest";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { Published } from "../../ipc/generated/tasks/Published";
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
const landed: Landed = { kind: "delta", ws: "ws-1", delta: moved };
const board = heldAt(3, 6).board;

describe("announceLanded", () => {
  beforeEach(() => vi.mocked(notify).mockReset());

  it("tells the center each announcement, on its workspace's lifetime, in its task's slot, the teams named as the deck names them", () => {
    announceLanded(landed, board, deps);
    const said = announcementsOf(landed, board, (teamId) => (teamId === "team-1" ? "api" : "web"));
    expect(said.length).toBeGreaterThan(0);
    expect(vi.mocked(notify).mock.calls.map(([notification]) => notification)).toEqual(
      said.map((one) => ({
        ...one.words,
        source: { type: "tasks", workspace: { id: "ws-1", instance: workspaces[0].instance }, taskId: one.taskId },
        tag: one.slot,
      })),
    );
  });

  it("says nothing of a workspace the deck no longer has: there is no board to open on a click", () => {
    announceLanded({ ...landed, ws: "ws-gone" }, board, deps);
    expect(notify).not.toHaveBeenCalled();
  });
});
