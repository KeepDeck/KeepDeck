import { expect, it } from "vitest";
import { openPlace, PLACE_WORDS, placeView, startOfTeam, type FolderFacts, type FolderTree } from "./newTeamPlace";

const FOLDERS = [{ id: "kernel", path: "/work/kernel" }, { id: "k0", path: "/work/k0" }];
const UART = "/trees/k0-uart";
const KEY = { checkout: "1:3", admin: "1:4" };
const tree = (path: string, registration = KEY): FolderTree => ({
  checkout: { path, registration, branch: "uart", head: null, detached: false, locked: false, prunable: false, changed: 0 },
  holders: { words: null, available: true },
});

it("opens on the worktree it was asked for, and puts nothing in its place once that is gone", () => {
  const draft = openPlace(FOLDERS, { folderId: "k0", tree: { path: UART, registration: KEY } });
  const view = (facts: Partial<FolderFacts>) =>
    placeView(FOLDERS, draft, { selection: draft.selection, repo: { isRepo: true, branch: "main" }, ...facts }, null);

  expect(view({ trees: [tree("/trees/other"), tree(UART)] })).toMatchObject({
    folderId: "k0", kind: "existing", location: { kind: "existing", folderId: "k0", path: UART, registration: KEY },
  });
  // Another worktree on the same branch is not the one asked for, at its path
  // or elsewhere.
  for (const other of [tree("/trees/other"), tree(UART, { ...KEY, admin: "1:5" })]) {
    expect(view({ trees: [other] })).toMatchObject({ location: null, trees: { note: PLACE_WORDS.treeGone } });
  }
  expect(view({ repo: { isRepo: false, branch: null } })).toMatchObject({
    location: null, main: null, status: { text: PLACE_WORDS.treeGone },
  });
});

it("opens a standing team's form on its own place, which is no change, and sends what the team leaves with a new worktree", () => {
  const draft = openPlace(FOLDERS, startOfTeam({ source: { folderId: "k0", registration: KEY }, location: { kind: "attached", cwd: UART } }, FOLDERS));
  const previous = { cwd: UART, branch: "uart", generation: 4 };
  const source = { instance: "i", folderId: "k0", checkout: "c" };
  const facts: FolderFacts = {
    selection: draft.selection,
    repo: { isRepo: true, branch: "main" },
    trees: [tree(UART), tree("/trees/gpio")],
    branches: ["main"],
    offer: { place: { path: "/work/kd-k0-1", branch: "kd/k0/1" }, held: null, source, previous },
  };
  const view = (change: Partial<typeof draft>) => placeView(FOLDERS, { ...draft, ...change }, facts, null, { from: UART });

  expect(view({})).toMatchObject({ folderId: "k0", kind: "existing", location: null, submit: PLACE_WORDS.save });
  const gpio = { path: "/trees/gpio", registration: KEY };
  expect(view({ tree: gpio }).location).toEqual({ kind: "existing", folderId: "k0", ...gpio });
  expect(view({ kind: "main" }).location).toEqual({ kind: "main", folderId: "k0" });
  expect(view({ kind: "new" }).location).toMatchObject({ kind: "new", source, previous });
});
