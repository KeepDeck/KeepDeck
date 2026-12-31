// FIRST, before anything that reaches the mocked IPC — see testSupport.
import { PERSON, resetCoreCommandTestState, setup, workspace } from "./testSupport";
import { beforeEach, describe, expect, it } from "vitest";
import type { Team, Workspace } from "../../domain/deck";
import { refusalText } from "../../presentation/lifecycleWords";

beforeEach(() => {
  resetCoreCommandTestState();
});

const FAILED: Team["location"] = {
  kind: "provisioning",
  intent: { repo: "/repo", path: "/wt/docs", branch: "kd/docs", index: 2 },
  error: "boom",
};
const CREATING: Team["location"] = {
  kind: "provisioning",
  intent: { repo: "/repo", path: "/wt/docs", branch: "kd/docs", index: 2 },
};

/** Two teams in the active workspace: api, ready on its own worktree with a
 * lead on it, and docs, wherever a case puts it. */
const teamed = (docs: Team["location"] = { kind: "attached", cwd: "/wt/docs" }): Workspace =>
  workspace({
    teams: [
      { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } },
      { id: "team-2", name: "docs", location: docs },
    ],
    panes: [{ id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
  });

describe("team process commands", () => {
  it("requests human confirmation and tells the caller whether a dialog opened", async () => {
    const { registry, requestSuspendTeam } = setup([teamed()]);
    requestSuspendTeam.mockReturnValueOnce(false);
    for (const confirming of [false, true]) {
      expect(await registry.execute("team.suspend", { team: "api" }, PERSON)).toEqual({
        ok: true, value: { workspaceId: "ws-1", teamId: "team-1", confirming },
      });
    }
    expect(requestSuspendTeam).toHaveBeenCalledWith("ws-1", "team-1");
  });

  it("returns every resume outcome from the same door the stage uses", async () => {
    const { registry, resumeTeam } = setup([teamed()]);
    const members = [{ paneId: "p1", outcome: { kind: "resuming" as const } }];
    resumeTeam.mockResolvedValueOnce(members);
    expect(await registry.execute("team.resume", { team: "team-1" }, PERSON)).toEqual({
      ok: true, value: { workspaceId: "ws-1", teamId: "team-1", members },
    });
    expect(resumeTeam).toHaveBeenCalledWith("ws-1", "team-1");
  });
});

describe("team.enter", () => {
  it("puts the person inside the team it names — by name or id, in the active workspace when none is named", async () => {
    const { registry, activateTeam } = setup([teamed()]);
    const byName = await registry.execute("team.enter", { team: "API" }, PERSON);
    expect(byName).toEqual({ ok: true, value: { workspaceId: "ws-1", teamId: "team-1" } });
    const byId = await registry.execute("team.enter", { team: "team-2", workspace: "web" }, PERSON);
    expect(byId.ok).toBe(true);
    expect(activateTeam.mock.calls).toEqual([
      ["ws-1", "team-1"],
      ["ws-1", "team-2"],
    ]);
  });

  it("enters a team in a workspace that is not the active one, when that workspace is named", async () => {
    const { registry, activateTeam } = setup([
      workspace({}),
      workspace({
        id: "ws-2",
        name: "site",
        teams: [{ id: "team-9", name: "docs", location: { kind: "attached", cwd: "/wt/docs" } }],
      }),
    ]);
    const result = await registry.execute("team.enter", { team: "docs", workspace: "site" }, PERSON);
    expect(result).toEqual({ ok: true, value: { workspaceId: "ws-2", teamId: "team-9" } });
    expect(activateTeam).toHaveBeenCalledWith("ws-2", "team-9");
    // And unnamed, the active workspace has no such team.
    const unnamed = await registry.execute("team.enter", { team: "docs" }, PERSON);
    expect(unnamed.ok).toBe(false);
  });

  it("refuses a team that is not here, and enters nothing", async () => {
    const { registry, activateTeam } = setup([teamed()]);
    const result = await registry.execute("team.enter", { team: "nowhere" }, PERSON);
    expect(result.ok).toBe(false);
    expect(activateTeam).not.toHaveBeenCalled();
  });
});

describe("team.rename", () => {
  it("renames the team through the deck, and answers the name it now has", async () => {
    const { registry, deck } = setup([teamed()]);
    const result = await registry.execute("team.rename", { team: "api", name: " platform " }, PERSON);
    expect(result).toEqual({
      ok: true,
      value: { workspaceId: "ws-1", teamId: "team-1", name: "platform" },
    });
    expect(deck.renameTeam).toHaveBeenCalledWith("ws-1", "team-1", "platform");
  });

  it("lets a team re-spell its own name — its current name is never 'taken' from itself", async () => {
    // "api" → "API" is a rename the domain performs; "api" → "api" is one it
    // ignores. The tool answers the name asked for either way: the deck
    // holds it after the call, which is all the answer promises.
    const { registry, deck } = setup([teamed()]);
    const respelled = await registry.execute("team.rename", { team: "api", name: "API" }, PERSON);
    expect(respelled).toEqual({ ok: true, value: { workspaceId: "ws-1", teamId: "team-1", name: "API" } });
    const same = await registry.execute("team.rename", { team: "api", name: "api" }, PERSON);
    expect(same.ok).toBe(true);
    expect(deck.renameTeam).toHaveBeenCalledTimes(2);
  });

  it("refuses a blank name, and a name another team here holds — in words, since the deck's rename is silent about both", async () => {
    const { registry, deck } = setup([teamed()]);
    const blank = await registry.execute("team.rename", { team: "api", name: "  " }, PERSON);
    expect(blank.ok).toBe(false);
    // However cased: the name is compared the way every team name is.
    const taken = await registry.execute("team.rename", { team: "api", name: "DOCS" }, PERSON);
    expect(taken.ok).toBe(false);
    if (!taken.ok) expect(taken.error.message).toContain("DOCS");
    expect(deck.renameTeam).not.toHaveBeenCalled();
  });
});

describe("team.retry", () => {
  it("re-issues a failed worktree create, and says where it is heading", async () => {
    const { registry, retryProvisioning } = setup([teamed(FAILED)]);
    const result = await registry.execute("team.retry", { team: "docs" }, PERSON);
    expect(result).toEqual({
      ok: true,
      value: {
        workspaceId: "ws-1",
        teamId: "team-2",
        worktree: { path: "/wt/docs", branch: "kd/docs" },
      },
    });
    expect(retryProvisioning).toHaveBeenCalledWith("ws-1", "team-2");
  });

  it("refuses a team with nothing to retry — one still creating, or one already running", async () => {
    // The card shows Retry only when it applies; an agent sees no card, so
    // the two cases the card hides are refused with their reasons.
    const { registry, retryProvisioning } = setup([teamed(CREATING)]);
    const still = await registry.execute("team.retry", { team: "docs" }, PERSON);
    expect(still.ok).toBe(false);
    if (!still.ok) expect(still.error.message).toContain("still being created");
    const running = await registry.execute("team.retry", { team: "api" }, PERSON);
    expect(running.ok).toBe(false);
    if (!running.ok) expect(running.error.message).toContain("not waiting on a worktree create");
    expect(retryProvisioning).not.toHaveBeenCalled();
  });

  it("says the machine's refusal instead of claiming the retry went", async () => {
    const { registry, retryProvisioning } = setup([teamed(FAILED)]);
    retryProvisioning.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "targetLeaving" } });
    const result = await registry.execute("team.retry", { team: "docs" }, PERSON);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toBe(refusalText({ kind: "targetLeaving" }));
  });
});

describe("team.disband", () => {
  it("called by an agent for the clean-up of a folder git cannot remove, says the folder is kept", async () => {
    const { registry, previewClose, close } = setup([teamed()]);
    const folder = { repo: "/repo", path: "/wt/api", branch: null, stays: true };
    previewClose.mockResolvedValueOnce({ refusal: null, stops: ["p1"], folders: [folder], creations: [], lastOf: null });
    const agent = { kind: "external", client: "mcp", pane: { id: "p1", workspaceId: "ws-1", label: "Claude" } } as const;
    const result = await registry.execute("team.disband", { team: "api", deleteWorktree: true }, agent);
    expect(result).toMatchObject({ ok: true, value: { folder: { kept: true } } });
    // The machine is told of it all the same: it knows the folder too.
    expect(close).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ consent: { stops: ["p1"], folders: [folder], tickets: [] } }));
  });

  it("called by an agent, does nothing when the machine would refuse it", async () => {
    const { registry, requestDisbandTeam, previewClose, close } = setup([teamed()]);
    previewClose.mockResolvedValueOnce({ refusal: { kind: "alreadyClosing" }, stops: [], folders: [], creations: [], lastOf: null });
    const agent = { kind: "external", client: "mcp", pane: { id: "p1", workspaceId: "ws-1", label: "Claude" } } as const;
    const result = await registry.execute("team.disband", { team: "api" }, agent);
    expect(result).toMatchObject({ ok: false, error: { message: refusalText({ kind: "alreadyClosing" }) } });
    expect(close).not.toHaveBeenCalled();
    expect(requestDisbandTeam).not.toHaveBeenCalled();
  });

  it("opens the confirm dialog for a person rather than disbanding on its own — the card's door, worktree offer and all", async () => {
    const { registry, requestDisbandTeam, close } = setup([teamed()]);
    // Nor does the clean-up an agent asks for skip the person's box.
    const result = await registry.execute("team.disband", { team: "api", deleteWorktree: true }, PERSON);
    expect(close).not.toHaveBeenCalled();
    expect(result).toEqual({
      ok: true,
      value: { workspaceId: "ws-1", teamId: "team-1", name: "api", confirm: "dialog" },
    });
    expect(requestDisbandTeam).toHaveBeenCalledWith("ws-1", "team-1");
  });

  it("offers to disband a team whose worktree is still being created, or failed — the card does in every state", async () => {
    // The dialog owns what disbanding a create in flight means (it waits
    // out the ticket and removes what it made); the tool only opens it.
    for (const location of [CREATING, FAILED]) {
      const { registry, requestDisbandTeam } = setup([teamed(location)]);
      const result = await registry.execute("team.disband", { team: "docs" }, PERSON);
      expect(result.ok).toBe(true);
      expect(requestDisbandTeam).toHaveBeenCalledWith("ws-1", "team-2");
    }
  });
});
