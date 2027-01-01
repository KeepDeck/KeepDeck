import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { RepoCheckout, Team, Workspace } from "../domain/deck";
import type { Claim, IntentOutcome } from "../domain/lifecycle";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { intentOutcomeText } from "./lifecycleWords";
import { keptHeadName, unheldRemovalWords, worktreeFolder, worktreeRemovalConfirm, worktreeTableView } from "./worktreeTableView";

const NOW = Date.parse("2026-11-16T12:00:00.000Z");
const attached = (id: string, name: string, cwd: string): Team => ({ id, name, location: { kind: "attached", cwd } });
const ws = (id: string, name: string, teams: Team[], over: Partial<Workspace> = {}): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name,
  cwd: "/repo",
  worktreeBaseDir: null,
  panes: [],
  teams,
  ...over,
});
const row = (path: string, over: Partial<RepoCheckout> = {}): RepoCheckout => ({
  path,
  selection: "seen",
  branch: `kd/${path.split("/").pop()}`,
  head: "2ce52ed0123456789",
  detached: false,
  locked: false,
  prunable: false,
  changed: 0,
  ...over,
});

const WEB = ws("ws-1", "Web", [attached("t1", "api", "/wt/api")]);
const SITE = ws("ws-2", "Site", [attached("t2", "docs", "/wt/docs")]);
const OLD = ws("ws-3", "Old", [attached("t3", "legacy", "/wt/legacy")], {
  archived: { at: "2026-11-01T00:00:00.000Z", phase: "archived" },
});
const DECK = [WEB, SITE, OLD];

/** The machine's claims, as it would answer for these folders. */
const CLAIMS: Record<string, Claim[]> = {
  "/wt/api": [{ kind: "team", team: "t1" }],
  "/wt/docs/": [{ kind: "session", session: 4 }, { kind: "team", team: "t2" }],
  "/wt/legacy": [{ kind: "team", team: "t3" }],
  "/wt/new": [{ kind: "creation", op: 7 }],
  "/wt/going": [{ kind: "team", team: "t1" }, { kind: "removal", op: 8 }],
  "/wt/stale": [{ kind: "team", team: "t-gone" }],
};
const claimsOf = (path: string) => CLAIMS[path] ?? [];
const SOURCE = { id: "root", path: WEB.cwd };
const table = (checkouts: RepoCheckout[], claims: (path: string) => Claim[] | null = claimsOf) =>
  present(
    worktreeTableView(checkouts.map((checkout) => ({ source: SOURCE, checkout, claims: claims(checkout.path) })), WEB, DECK),
    "worktree table",
  );

describe("worktreeTableView", () => {
  it("names who holds each checkout — this workspace's team, another's, an archive's — and offers Remove only when nobody does", () => {
    const { rows } = table(
      [row("/repo", { branch: "main" }), row("/wt/api"), row("/wt/docs/"), row("/wt/legacy"), row("/wt/orphan", { changed: 3 })],
    );
    expect(rows.map((r) => [r.holder, r.holderKind, r.removable])).toEqual([
      ["workspace folder", "root", false],
      ["api", "team", false],
      ["docs · Site", "team", false],
      ["legacy · Old (archived)", "team", false],
      ["no team", "free", true],
    ]);
    expect([rows[4].state, rows[4].stateKind]).toEqual(["3 uncommitted", "changed"]);
    const unknown = row("/wt/unknown", { selection: undefined });
    const alone = table([unknown]);
    expect(alone).toMatchObject({ removable: false, rows: [{ holderKind: "free" }] });
    const mixed = table([unknown, row("/wt/api"), row("/wt/orphan")]);
    expect(mixed.rows.map((r) => r.removable)).toEqual([false, false, true]);
    expect(mixed.rows[1].team?.teamId).toBe("t1");
    expect(table([row("/wt/orphan")]).removable).toBe(true);
    expect(table([row("/wt/api")]).removable).toBe(false);
    // A team can be opened from its row — unless its workspace is archived.
    expect(rows.map((r) => r.team)).toEqual([
      null,
      { wsId: "ws-1", teamId: "t1" },
      { wsId: "ws-2", teamId: "t2" },
      null,
      null,
    ]);
  });

  it("says a worktree is being made or removed — ahead of any team on it — and offers no Remove for either", () => {
    const { rows } = table([row("/wt/new"), row("/wt/going"), row("/wt/stale")]);
    expect(rows.map((r) => [r.holder, r.holderKind, r.removable, r.team])).toEqual([
      ["being created", "busy", false, null],
      ["being removed", "busy", false, null],
      // A team the deck does not show still holds it, by the machine's word:
      // in use, and not offered for a removal the machine would refuse.
      ["in use", "busy", false, null],
    ]);
  });

  it("starts a team in any worktree that is there, a used one too, but not while it is made or removed", () => {
    const { rows } = table([row("/wt/orphan"), row("/wt/api"), row("/wt/lost", { prunable: true }), row("/wt/new"), row("/wt/going")]);
    expect(rows.map((r) => r.startable)).toEqual([true, true, false, false, false]);
  });

  it("holds a checkout a session runs in, or whose claims could not be read — «free» is the machine's word only", () => {
    const claims = (path: string): Claim[] | null =>
      path === "/wt/running"
        ? [{ kind: "session", session: 4 }]
        : path === "/wt/starting"
          ? [{ kind: "launch", attempt: 2 }]
          : path === "/wt/unread"
            ? null
            : [];
    const { rows } = table([row("/wt/running"), row("/wt/starting"), row("/wt/unread"), row("/wt/orphan")], claims);
    expect(rows.map((r) => [r.holder, r.holderKind, r.removable])).toEqual([
      ["in use", "busy", false],
      // A launch admitted there, not yet a session: held all the same.
      ["in use", "busy", false],
      ["unknown", "busy", false],
      ["no team", "free", true],
    ]);
  });

  it("says what is in a checkout: clean, unknown, a folder that is gone, a lock", () => {
    const { rows } = table(
      [
        row("/a"),
        row("/b", { changed: null, selection: null }),
        row("/c", { prunable: true, changed: null }),
        row("/d", { locked: true }),
        row("/e", { branch: null, detached: true }),
      ],
    );
    expect(rows.map((r) => [r.state, r.stateKind])).toEqual([
      ["clean", "clean"],
      ["unknown", "unknown"],
      ["folder gone", "gone"],
      ["clean · locked", "clean"],
      ["clean", "clean"],
    ]);
    // A folder that is gone, or a locked one, is not offered for removal.
    expect(rows.map((r) => r.removable)).toEqual([true, false, false, false, true]);
    expect([rows[4].branch, rows[4].detached]).toEqual(["2ce52ed", true]);
  });

  it("shows a folder short: the repository by its name, a checkout beside it relative to the folder they share", () => {
    expect(worktreeFolder("/Users/me/Projects/KeepDeck/Workspace", "/Users/me/Projects/KeepDeck/Workspace/")).toBe("Workspace");
    expect(worktreeFolder("/Users/me/Projects/KeepDeck/test/kd-1", "/Users/me/Projects/KeepDeck/Workspace")).toBe("test/kd-1");
    expect(worktreeFolder("/Users/me/Projects/KeepDeck/Workspace/.claude/wt/a", "/Users/me/Projects/KeepDeck/Workspace")).toBe(
      "Workspace/.claude/wt/a",
    );
    expect(worktreeFolder("/elsewhere/wt", "/Users/me/Projects/KeepDeck/Workspace")).toBe("/elsewhere/wt");
  });
});

describe("worktreeRemovalConfirm", () => {
  it("asks to lose uncommitted work in so many words, and keeps the branch", () => {
    const confirm = worktreeRemovalConfirm({ source: SOURCE, checkout: row("/wt/orphan", { changed: 2 }) }, WEB, NOW);
    expect(confirm.title).toBe("Remove the worktree “orphan”?");
    expect(confirm.message).toContain("Its 2 changed entries are lost with the folder");
    expect(confirm.message).toContain("Its branch kd/orphan stays");
    expect(confirm).toMatchObject({ confirmLabel: "Remove and lose the changes", request: { discardDirty: true } });
    expect(confirm.request.keepHeadAs).toBeUndefined();
  });

  it("keeps a detached checkout's commit as a tag, named for the workspace and the folder", () => {
    const checkout = row("/wt/deck preview", { branch: null, detached: true });
    const confirm = worktreeRemovalConfirm({ source: SOURCE, checkout }, ws("w", "KeepDeck Web", []), NOW);
    expect(confirm.request.keepHeadAs).toBe("archive/KeepDeck-Web/deck-preview-2026-11-16");
    expect(confirm.message).toContain("its commit 2ce52ed is kept as the tag archive/KeepDeck-Web/deck-preview-2026-11-16");
    expect(confirm).toMatchObject({ confirmLabel: "Remove", request: { discardDirty: false } });
  });

  it("names a tag git takes, whatever the names hold", () => {
    expect(keptHeadName(ws("w", "Проект: 1/2", []), "/wt/a b..c.lock", NOW)).toBe("archive/1-2/a-b-c-lock-2026-11-16");
    expect(keptHeadName(ws("w", "Проект", []), "/wt/x", NOW)).toBe("archive/workspace/x-2026-11-16");
  });
});

describe("unheldRemovalWords", () => {
  const accepted: IntentOutcome = { kind: "accepted", op: 3, minted: { workspace: null, team: null, panes: [] } };

  it("says the removal is under way, and the tag its commit is kept under", () => {
    expect(unheldRemovalWords(accepted, undefined)).toBe("Removing it.");
    expect(unheldRemovalWords(accepted, "archive/web/a-2026-11-16")).toBe("Removing it. Its commit is kept as archive/web/a-2026-11-16.");
  });

  it("says a folder held by now was left alone, and any other refusal in the machine's words", () => {
    expect(unheldRemovalWords({ kind: "refused", refusal: { kind: "busy" } }, undefined)).toBe("Something holds it now, so it was left as it is.");
    const barred: IntentOutcome = { kind: "refused", refusal: { kind: "barrierUp" } };
    expect(unheldRemovalWords(barred, undefined)).toBe(intentOutcomeText(barred));
  });
});
