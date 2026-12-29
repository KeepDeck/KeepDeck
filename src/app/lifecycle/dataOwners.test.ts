import { describe, expect, it, vi } from "vitest";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandOwner } from "../lifecycleSnapshot";
import { createMailOwner } from "./mail";
import { createNoticesOwner } from "./notices";
import { createPluginsOwner } from "./plugins";

describe("the notices' owner", () => {
  it("reports an interrupted worktree operation under its own notification tag", async () => {
    const notify = vi.fn(async () => true);
    const owner = createNoticesOwner({ notify });
    for (const partial of [false, true]) {
      const cmd: Cmd = { kind: "worktreeRecovery", workspace: "ws-a", path: "/wt/1", partial };
      expect(await carry(owner, cmd)).toEqual({ kind: "applied", revision: null });
      expect(notify).toHaveBeenLastCalledWith(expect.objectContaining({
        title: partial ? "Worktree operation partially completed" : "Worktree result unknown",
        body: expect.stringContaining("/wt/1"), severity: "warning", tag: "worktree-recovery:1:/wt/1",
      }));
    }
  });

  it("leaves one notice per worktree a cleanup could not delete, replaced rather than stacked", async () => {
    const notify = vi.fn(async () => true);
    const owner = createNoticesOwner({ notify });
    const cmd: Cmd = { kind: "worktreeNotDeleted", workspace: "ws-a", path: "/wt/1", reason: "busy" };
    expect(await carry(owner, cmd)).toEqual({ kind: "applied", revision: null });
    await carry(owner, cmd);
    expect(notify).toHaveBeenCalledTimes(2);
    expect(notify).toHaveBeenLastCalledWith(expect.objectContaining({ title: "Failed to delete worktree", body: "/wt/1: busy", severity: "warning", tag: "worktree-not-deleted:/wt/1" }));
    expect((await carry(owner, { kind: "retainPanes", panes: [] })).kind).toBe("rejected");
  });
});

const carry = (owner: CommandOwner, cmd: Cmd) => owner.carry({ id: { op: 1, index: 0 }, owner: "boards", cmd });

describe("the mail's owner", () => {
  it("forgets a closed pane's mail and, at boot, every pane's not on the deck", async () => {
    const mail = { forget: vi.fn(), retain: vi.fn() };
    const owner = createMailOwner(mail);
    expect(await carry(owner, { kind: "forgetPaneMail", workspace: "ws-a", pane: "pane-2" })).toEqual({ kind: "applied", revision: null });
    expect(mail.forget).toHaveBeenCalledWith(new Set(["pane-2"]));
    await carry(owner, { kind: "retainPanes", panes: ["pane-1", "pane-3"] });
    expect(mail.retain).toHaveBeenCalledWith(new Set(["pane-1", "pane-3"]));
    expect((await carry(owner, { kind: "forgetBoards", workspace: "ws-a" })).kind).toBe("rejected");
  });
});

describe("the plugins' owner", () => {
  it("lets go of the terminals the plugins kept in a forgotten workspace, saying whether there were any", async () => {
    const kept = new Set(["ws-a"]);
    const releaseWorkspace = vi.fn(async (workspace: string) => kept.delete(workspace));
    const owner = createPluginsOwner({ releaseWorkspace });
    expect(await carry(owner, { kind: "releasePlugins", workspace: "ws-a" })).toEqual({ kind: "applied", revision: null });
    expect(releaseWorkspace).toHaveBeenCalledWith("ws-a");
    // Asked again — after a relaunch, or a repeat — it finds none.
    expect(await carry(owner, { kind: "releasePlugins", workspace: "ws-a" })).toEqual({ kind: "unchanged", revision: null });
    expect((await carry(owner, { kind: "forgetPaneMail", workspace: "ws-a", pane: "pane-2" })).kind).toBe("rejected");
    expect(releaseWorkspace).toHaveBeenCalledTimes(2);
  });

  it("does not hide a terminal it could not let go of: the failure is the command's", async () => {
    const owner = createPluginsOwner({ releaseWorkspace: () => Promise.reject(new Error("the core is gone")) });
    await expect(carry(owner, { kind: "releasePlugins", workspace: "ws-a" })).rejects.toThrow("the core is gone");
  });
});
