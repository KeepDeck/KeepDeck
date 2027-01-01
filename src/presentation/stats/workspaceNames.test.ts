import { describe, expect, it } from "vitest";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import { wholeName, workspaceKey, workspaceNames, type DeckWorkspace } from "./workspaceNames";

const token = (id: string, over: Partial<UsedWorkspace> = {}): UsedWorkspace => ({
  identity: { kind: "token", id }, name: "Deck", folder: "/work/deck", first: "2026-12-01", last: "2026-12-22", ...over,
});
const number = (folder: string, over: Partial<UsedWorkspace> = {}) => token("", { identity: { kind: "number", id: "ws-3", folder }, folder, ...over });
const earlier = (folder: string, name: string, over: Partial<UsedWorkspace> = {}) =>
  token("", { identity: { kind: "earlier", id: "ws-3", folder, name }, name, folder, ...over });

const names = (workspaces: UsedWorkspace[], deck: DeckWorkspace[] = []) => {
  const all = workspaceNames(workspaces, deck, "2026-12-22");
  return workspaces.map((workspace) => wholeName(all.get(workspaceKey(workspace.identity)) ?? { name: "?", source: null }));
};

describe("the name of a workspace", () => {
  it("is the one it has in the deck now, else its last one, and it says that it is closed", () => {
    expect(names([token("ws-a", { name: "Before" }), token("ws-b", { name: "Gone" })], [{ id: "ws-a", name: "Now", folders: [{ path: "/work/deck" }] }])).toEqual(["Now", "Gone · closed"]);
  });

  it("is the deck's for an old number only in the folder the deck has for it, and never for an earlier holder", () => {
    const deck = [{ id: "ws-3", name: "Now", folders: [{ path: "/work/new" }] }];
    expect(names([number("/work/new"), number("/work/old", { name: "Old" }), earlier("/work/new", "First")], deck)).toEqual(["Now", "Old · closed", "First · closed"]);
    expect(names([token("ws-3")], [{ id: "ws-3", name: "Moved", folders: [{ path: "/elsewhere" }] }]), "a token goes with its workspace").toEqual(["Moved"]);
  });

  it("has the folder with it beside another of the same name, as much of it as tells them apart", () => {
    const deck = [{ id: "ws-a", name: "Deck", folders: [{ path: "/work/deck" }] }];
    expect(names([token("ws-a"), token("ws-b", { folder: "/work/other" })], deck)).toEqual(["Deck · deck", "Deck · closed, other"]);
    expect(names([token("ws-a"), token("ws-b", { folder: "/play/deck" })], deck)).toEqual(["Deck · work/deck", "Deck · closed, play/deck"]);
    expect(names([token("ws-a"), token("ws-b", { folder: "/play/work/deck" })], deck)).toEqual(["Deck · /work/deck", "Deck · closed, play/work/deck"]);
  });

  it("has the days it was used on with it in the same folder, a year only when it is not this one", () => {
    expect(names([
      token("ws-a", { first: "2026-08-30", last: "2026-09-11" }),
      token("ws-b", { first: "2026-09-12", last: "2026-09-12" }),
      token("ws-c", { first: "2025-03-01", last: "2025-03-09" }),
      token("ws-d", { first: "2025-12-30", last: "2026-01-02", folder: "/else/where" }),
    ])).toEqual([
      "Deck · closed, 30 Aug to 11 Sep",
      "Deck · closed, 12 Sep",
      "Deck · closed, 1 to 9 Mar 2025",
      "Deck · closed, where",
    ]);
  });

  it("is plain however often it is given", () => {
    expect(names([token("ws-a"), token("ws-a")], [{ id: "ws-a", name: "Deck", folders: [{ path: "/work/deck" }] }])).toEqual(["Deck", "Deck"]);
    expect(names([token("ws-a"), token("ws-a"), token("ws-b", { folder: "/work/other" })])).toEqual(["Deck · closed, deck", "Deck · closed, deck", "Deck · closed, other"]);
  });

  it("is told apart from what a workspace of the deck is called now", () => {
    expect(names([token("ws-a", { name: "Before" }), token("ws-b", { name: "Deck", folder: "/work/b" })], [{ id: "ws-a", name: "Deck", folders: [{ path: "/work/a" }] }])).toEqual(["Deck · a", "Deck · closed, b"]);
  });
});

describe("workspaceKey", () => {
  it("is one text for one identity, however its parts are ordered", () => {
    expect(workspaceKey({ kind: "number", id: "ws-3", folder: "/a" })).toBe(workspaceKey({ folder: "/a", id: "ws-3", kind: "number" }));
    expect(workspaceKey({ kind: "number", id: "ws-3", folder: "/a" })).not.toBe(workspaceKey({ kind: "earlier", id: "ws-3", folder: "/a", name: "" }));
  });
});
