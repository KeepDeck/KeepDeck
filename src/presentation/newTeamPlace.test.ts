import { expect, it } from "vitest";
import { openPlace, PLACE_WORDS, placeView, type FolderFacts, type FolderTree } from "./newTeamPlace";

const FOLDERS = [{ id: "kernel", path: "/work/kernel" }, { id: "k0", path: "/work/k0" }];
const UART = "/trees/k0-uart";
const tree = (path: string): FolderTree => ({
  checkout: { path, branch: "uart", head: null, detached: false, locked: false, prunable: false, changed: 0 },
  holders: { words: null, available: true },
});

it("opens on the worktree it was asked for, and puts nothing in its place once that is gone", () => {
  const draft = openPlace(FOLDERS, { folderId: "k0", tree: UART });
  const view = (facts: Partial<FolderFacts>) =>
    placeView(FOLDERS, draft, { selection: draft.selection, repo: { isRepo: true, branch: "main" }, ...facts }, null);

  expect(view({ trees: [tree("/trees/other"), tree(UART)] })).toMatchObject({
    folderId: "k0", kind: "existing", location: { kind: "existing", folderId: "k0", path: UART },
  });
  // Another worktree on the same branch is not the one asked for.
  expect(view({ trees: [tree("/trees/other")] })).toMatchObject({ location: null, trees: { note: PLACE_WORDS.treeGone } });
  expect(view({ repo: { isRepo: false, branch: null } })).toMatchObject({
    location: null, main: null, status: { text: PLACE_WORDS.treeGone },
  });
});
