import { expect, it } from "vitest";
import type { CheckedTeamTarget } from "../ipc/generated/lifecycle/CheckedTeamTarget";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";
import {
  dropTree, forgetFolder, openPlace, PLACE_WORDS, placeView, startOfTeam, startTree,
  type FolderFacts, type FolderTree, type PlaceDraft, type PlaceFacts,
} from "./newTeamPlace";

const KERNEL = { id: "kernel", path: "/work/kernel" };
const K0 = { id: "k0", path: "/work/k0" };
const FOLDERS = [KERNEL, K0];
const UART = "/trees/k0-uart";
const KEY = { checkout: "1:3", admin: "1:4" };
const tree = (path: string, registration = KEY): FolderTree => ({
  checkout: { path, registration, branch: "uart", head: null, detached: false, locked: false, prunable: false, changed: 0 },
  holders: { words: null, available: true },
});
/** Both folders read as repositories, with what is given in place of that. */
const read = (folders: Record<string, Partial<FolderFacts>>, over: Partial<PlaceFacts> = {}): PlaceFacts => ({
  folders: new Map(FOLDERS.map(({ id, path }) => [id, { path, repo: { isRepo: true, branch: "main" }, trees: [], ...folders[id] }])),
  source: null, check: null, chosen: null, ...over,
});
const note = (view: ReturnType<typeof placeView>, id: string) =>
  view.groups.find(({ folder: { pick } }) => pick?.kind === "folder" && pick.folderId === id)?.note?.text;
const checked = (cwd: string, over: Partial<CheckedTeamTarget>): CheckedTeamTarget => ({
  request: { workspace: "ws-1", instance: "i", team: null, folderId: "new", target: { kind: "attach", path: cwd } },
  previous: null, folder: cwd, resolvedFolder: cwd, folderKey: "1:2", folderIdentity: null,
  cwd, resolved: cwd, directoryKey: null, directoryIdentity: null, source: { folderId: "new" }, git: null, ...over,
});

it("opens on the worktree it was asked for, and puts nothing in its place once that is gone", () => {
  const draft = openPlace(FOLDERS, { folderId: "k0", tree: { path: UART, registration: KEY } }, false);
  const view = (k0: Partial<FolderFacts>) => placeView(FOLDERS, draft, read({ k0 }));

  expect(view({ trees: [tree("/trees/other"), tree(UART)] }).location).toEqual({ kind: "existing", folderId: "k0", path: UART, registration: KEY });
  // Another worktree on the same branch is not the one asked for, at its path
  // or elsewhere.
  for (const other of [tree("/trees/other"), tree(UART, { ...KEY, admin: "1:5" })]) {
    const gone = view({ trees: [other] });
    expect(gone.location).toBeNull();
    expect(note(gone, "k0")).toBe(PLACE_WORDS.treeGone);
  }
  // Worktrees still being read: it is not called gone yet.
  expect(note(view({ trees: undefined }), "k0")).toBeUndefined();
  const plain = view({ repo: { isRepo: false, branch: null } });
  expect(plain.location).toBeNull();
  expect(note(plain, "k0")).toBe(PLACE_WORDS.treeGone);
  // Its folder left the project while the form stood.
  expect(placeView([KERNEL], draft, read({}))).toMatchObject({ location: null, note: { text: PLACE_WORDS.folderGone } });
});

it("takes with a removed folder what was chosen in it, and leaves another choice", () => {
  const making = { selection: 3, folderId: "k0", path: "/trees/mine", branch: "mine", base: null };
  const fresh = { selection: 4, folderId: null, path: null, branch: null, base: null };
  // The new worktree's repository goes: so does what was typed for it.
  expect(forgetFolder({ picked: { kind: "new" }, making }, "k0", null)).toEqual({ picked: null, making: fresh });
  // A folder of the system's dialog that turned out to be in the removed one.
  const chosen = { kind: "chosen" as const, path: "/work/k0/sub", ask: 1 };
  expect(forgetFolder({ picked: chosen, making }, "k0", "k0").picked).toBeNull();
  // One not proved yet goes with the folder whose row it is.
  const pending = { kind: "chosen" as const, path: "/work/k0", ask: 2 };
  expect(forgetFolder({ picked: pending, making }, "k0", null, ["/work/k0"]).picked).toBeNull();
  const other = { kind: "folder" as const, folderId: "kernel" };
  expect(forgetFolder({ picked: other, making }, "k0", "kernel")).toEqual({ picked: other, making: fresh });
});

it("keeps the folder of the row a worktree was picked from, when two folders list it", () => {
  const facts = read({ kernel: { trees: [tree(UART)] }, k0: { trees: [tree(UART)] } });
  const rows = placeView(FOLDERS, openPlace(FOLDERS, undefined, false), facts).groups.map(({ trees }) => trees[0]?.pick);
  for (const [at, folderId] of ["kernel", "k0"].entries()) {
    const view = placeView(FOLDERS, { ...openPlace(FOLDERS, undefined, false), picked: rows[at] ?? null }, facts);
    expect(view.location).toMatchObject({ kind: "existing", folderId, path: UART });
    expect(view.groups.flatMap(({ trees }) => trees).filter(({ picked }) => picked)).toHaveLength(1);
  }
});

it("opens a standing team's form on its own place, which is no change, and sends what the team leaves with a new worktree", () => {
  const draft = openPlace(FOLDERS, startOfTeam({ source: { folderId: "k0", registration: KEY }, location: { kind: "attached", cwd: UART } }, FOLDERS), true);
  const previous = { cwd: UART, branch: "uart", generation: 4 };
  const source = { instance: "i", folderId: "k0", checkout: "c" };
  const facts = read({ k0: { trees: [tree(UART), tree("/trees/gpio")] } }, {
    source: { selection: 1, branches: ["main"], offer: { place: { path: "/work/kd-k0-1", branch: "kd/k0/1" }, held: null, source, previous } },
  });
  const view = (change: Partial<PlaceDraft>) => placeView(FOLDERS, { ...draft, ...change }, facts, { from: UART, confirmed: true });

  expect(view({})).toMatchObject({ location: null, note: null, submit: PLACE_WORDS.save });
  const gpio = { path: "/trees/gpio", registration: KEY };
  expect(view({ picked: { kind: "tree", folderId: "k0", tree: gpio } }).location).toEqual({ kind: "existing", folderId: "k0", ...gpio });
  expect(view({ picked: { kind: "folder", folderId: "k0" } }).location).toEqual({ kind: "main", folderId: "k0" });
  const making = startTree(draft, "k0", FOLDERS);
  expect(view(making).location).toMatchObject({ kind: "new", source, previous });
  // It may have been made already: nothing is left to send again.
  expect(view(dropTree(making))).toMatchObject({ location: null, tree: null });
});

it("makes a worktree from no other repository when the picked folder has none, and tells clones of one name apart", () => {
  const clone = { id: "clone", path: "/old/kernel" };
  const folders = [KERNEL, clone];
  const draft = startTree(openPlace(folders, { folderId: "clone", tree: null }, false), "clone", folders);
  const view = (repo: FolderFacts["repo"]) => placeView(folders, draft, {
    ...read({}), folders: new Map([["kernel", { path: KERNEL.path, repo: { isRepo: true, branch: "main" } }], ["clone", { path: clone.path, repo }]]),
  });
  for (const repo of [undefined, null, { isRepo: false, branch: null }]) {
    expect(view(repo)).toMatchObject({ repositoryId: null, tree: null, location: null });
  }
  const both = view({ isRepo: true, branch: "main" });
  expect(both.repositoryId).toBe("clone");
  expect(both.repositories.map(({ current }) => current)).toEqual([KERNEL.path, clone.path]);
});

it("lets a team no folder was proved for choose the directory it has, and picks nothing for it", () => {
  const start = startOfTeam({ source: null, location: { kind: "attached", cwd: K0.path } }, [K0]);
  const draft = openPlace([K0], start, true);
  const view = (change: Partial<PlaceDraft>) => placeView([K0], { ...draft, ...change }, read({}), { from: K0.path, confirmed: false });
  expect(view({})).toMatchObject({ location: null, note: { text: PLACE_WORDS.unpicked } });
  expect(view({ picked: { kind: "folder", folderId: "k0" } }).location).toEqual({ kind: "main", folderId: "k0" });
});

it("sends a chosen folder as it was checked, says what it adds to the project, and drops the answer to an earlier choice", () => {
  const draft = (ask: number): PlaceDraft => ({ ...openPlace([], undefined, false), picked: { kind: "chosen", path: "/work/notes", ask } });
  const attach = checked("/work/notes", { attach: { id: "new", path: "/work/notes" } });
  const answer: TeamTargetPreview = { kind: "ready", checked: attach, users: [], requiresShare: false };
  const view = (ask: number, path = "/work/notes") => placeView([], draft(ask), read({}, { chosen: { ask: 1, path, answer } }));
  expect(view(1)).toMatchObject({
    groups: [{ folder: { path: "/work/notes", verdict: { kind: "ready", text: PLACE_WORDS.attaches, card: true } } }], location: { kind: "checked", checked: attach, users: [] },
  });
  // Checked again, the same folder keeps its row and is not sent; another's
  // answer is nobody's, and the row waits for its own.
  expect(view(2)).toMatchObject({ groups: [{ folder: { path: "/work/notes", verdict: { kind: "checking" } } }], location: null });
  expect(view(2, "/work/other")).toMatchObject({ groups: [{ folder: { path: "/work/notes", branch: null, verdict: { kind: "checking" } } }], location: null });
  // A refused folder keeps its row, which says why.
  const refused: TeamTargetPreview = { kind: "refused", refusal: { kind: "linkedFolder", path: "/work/notes" } };
  expect(placeView([], draft(1), read({}, { chosen: { ask: 1, path: "/work/notes", answer: refused } }))).toMatchObject({
    groups: [{ folder: { path: "/work/notes", verdict: { kind: "refused", text: PLACE_WORDS.linkedWorktree } } }], location: null,
  });
  // A folder listed already is checked on its own row, with no second one.
  const own = placeView(FOLDERS, { ...draft(1), picked: { kind: "chosen", path: K0.path, ask: 1 } }, read({}));
  expect(own.groups).toHaveLength(FOLDERS.length);
  expect(own.groups[1].folder).toMatchObject({ picked: true, verdict: { kind: "checking", card: false } });

  // One the project lists already is that row, and adds nothing.
  const held = checked(UART, { source: { folderId: "k0", registration: KEY } });
  const listed = placeView(FOLDERS, draft(1), read({ k0: { trees: [tree(UART)] } }, { chosen: { ask: 1, path: "/work/notes", answer: { ...answer, checked: held } } }));
  expect(listed).toMatchObject({ note: null, location: { kind: "checked", checked: held } });
  expect(listed.groups).toHaveLength(FOLDERS.length);
  expect(listed.groups[1].trees[0].picked).toBe(true);
});
