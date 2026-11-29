import { describe, expect, it } from "vitest";
import type { Pane, Workspace } from "../domain/deck";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import { startFreshAsk, startFreshAsks, startFreshPick, startFreshPickOf, startFreshRolesOf, type StartFreshRoles } from "./startFreshView";

const pane = (id: string, teamId: string, role: string): Pane => ({
  id,
  agentType: "claude",
  team: { teamId, role, roleId: null },
});

/** A pane blocked on a lost worktree team, and — when `rootRoles` is given
 * — a team on the workspace root holding those roles. */
const deck = (role: string, rootRoles?: string[]): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "ws",
  cwd: "/repo",
  worktreeBaseDir: null,
  teams: [
    { id: "team-lost", name: "lost", location: { kind: "attached", cwd: "/repo/wt-gone" } },
    ...(rootRoles ? [{ id: "team-root", name: "root", location: { kind: "attached" as const, cwd: "/repo" } }] : []),
  ],
  panes: [pane("mover", "team-lost", role), ...(rootRoles ?? []).map((r, i) => pane(`r${i}`, "team-root", r))],
});

const seat = (address: string) => ({ address, roleId: null });

describe("startFreshAsk — what the catalog is asked before the move", () => {
  it("is the root team's seats and the pane's own", () => {
    const ws = deck("impl-1", ["lead", "impl-1"]);
    expect(startFreshAsk(ws, ws.panes[0])).toEqual({ held: [seat("lead"), seat("impl-1")], seat: seat("impl-1") });
  });

  it("is a team holding nobody when no team works on the root — the move makes one", () => {
    const ws = deck("lead");
    expect(startFreshAsk(ws, ws.panes[0])).toEqual({ held: [], seat: seat("lead") });
  });

  it("is asked for every blocked pane, and no other", () => {
    const ws = deck("lead", ["lead"]);
    expect([...startFreshAsks([ws], { mover: "/repo/wt-gone" }).keys()]).toEqual(["mover"]);
  });
});

describe("startFreshRolesOf — what the card asks, from the catalog's answer", () => {
  it("asks nothing while the catalog has not answered, nor when the role carries", () => {
    expect(startFreshRolesOf(undefined, shipped.roles)).toEqual({ kind: "reading" });
    expect(startFreshRolesOf({ kind: "admitted", seat: seat("impl-2") }, shipped.roles)).toEqual({ kind: "carries" });
  });

  it("offers the roles the catalog says the team is open to when the pane's cannot come", () => {
    const fresh = startFreshRolesOf({ kind: "refused", refusal: { why: { kind: "taken" }, address: "lead", open: [{ role: "impl", address: "impl-1" }] } }, shipped.roles);
    if (fresh.kind !== "pick") throw new Error(`asked ${fresh.kind}`);
    expect(fresh.roles.optionsFor("impl").map((option) => option.value)).toEqual(["impl"]);
  });
});

describe("startFreshPickOf — the pick the card holds", () => {
  it("is kept while the catalog is asked, and let go once an answer excludes it", () => {
    expect(startFreshPickOf({ kind: "reading" }, "impl")).toBe("impl");
    const open = startFreshRolesOf({ kind: "refused", refusal: { why: { kind: "taken" }, address: "lead", open: [{ role: "impl", address: "impl-1" }] } }, shipped.roles);
    expect(startFreshPickOf(open, "impl")).toBe("impl");
    expect(startFreshPickOf(open, "reviewer")).toBe("");
  });
});

describe("startFreshPick — when Start fresh may be pressed", () => {
  it("not while the catalog is asked; at once when the role carries; else once a role is picked, asked by its id", () => {
    expect(startFreshPick({ kind: "reading" }, "")).toEqual({ ready: false, role: undefined });
    expect(startFreshPick({ kind: "carries" }, "")).toEqual({ ready: true, role: undefined });
    const pick: StartFreshRoles = startFreshRolesOf({ kind: "refused", refusal: { why: { kind: "taken" }, address: "lead", open: [{ role: "impl", address: "impl-1" }] } }, shipped.roles);
    expect(startFreshPick(pick, "")).toEqual({ ready: false, role: undefined });
    // The role, not the address shown: a head of one's own shows `lead`,
    // which asked as an address is the built-in.
    expect(startFreshPick(pick, "impl")).toEqual({ ready: true, role: "impl" });
  });
});
