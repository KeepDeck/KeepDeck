import { describe, expect, it } from "vitest";
import type { Project, ProjectArchived } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { folderAddView, projectFolderGroups, projectsWindowView, type ProjectsWindowInput } from "./projectsWindowView";

const NOW = Date.parse("2026-11-16T12:00:00.000Z");
const HOURS = (n: number) => new Date(NOW - n * 3_600_000).toISOString();
const makeProject = (id: string, name: string, cwd: string, archived?: ProjectArchived, over: Partial<Project> = {}): Project => ({
  id,
  instance: createProjectInstance(),
  name,
  folders: [{ id: "root", path: cwd }],
  worktreeBaseDir: null,
  panes: [],
  ...(archived && { archived }),
  ...over,
});
const DECK = [
  makeProject("ws-1", "KeepDeck", "/Users/me/keepdeck", undefined, {
    teams: [{ id: "t1", name: "api", location: { kind: "attached", cwd: "/Users/me/keepdeck" } }],
    panes: [
      { id: "p1", agentType: "claude", team: { roleId: null, teamId: "t1", role: "lead" } },
      { id: "p2", agentType: "claude", team: { roleId: null, teamId: "t1", role: "impl-1" } },
    ],
  }),
  makeProject("ws-2", "Site", "/Users/me/site", undefined, {
    folders: [{ id: "site", path: "/Users/me/site" }, { id: "notes", path: "/Users/me/research-notes" }],
  }),
  makeProject("ws-3", "Old blog", "/Users/me/blog", { at: HOURS(50), phase: "archived" }),
  makeProject("ws-4", "Spike", "/tmp/spike", { at: HOURS(2), phase: "archived" }),
];
const view = (over: Partial<ProjectsWindowInput> = {}) =>
  projectsWindowView({ projects: DECK, activeId: "ws-1", query: "", focus: null, now: NOW, ...over });
const ids = (rows: readonly { id: string }[]) => rows.map((row) => row.id);

describe("projectsWindowView — the list", () => {
  it("lists the strip's projects, then the archived ones newest first, counted", () => {
    const v = view();
    expect([v.inStrip.label, v.inStrip.count]).toEqual(["Active", 2]);
    expect(ids(v.inStrip.rows)).toEqual(["ws-1", "ws-2"]);
    expect([v.archived.label, v.archived.count]).toEqual(["Archived", 2]);
    expect(ids(v.archived.rows)).toEqual(["ws-4", "ws-3"]);
  });

  it("counts teams beside a project in use, and says when each archive was put away", () => {
    const v = view();
    expect(v.inStrip.rows.map((row) => row.meta)).toEqual(["1 team", "0 teams"]);
    expect(v.archived.rows.map((row) => row.meta)).toEqual(["2h ago", "2d ago"]);
  });

  it("finds a project by its name or its folder, whatever the case", () => {
    expect(ids(view({ query: "BLOG" }).archived.rows)).toEqual(["ws-3"]);
    expect(ids(view({ query: "/tmp" }).archived.rows)).toEqual(["ws-4"]);
    expect(ids(view({ query: "  site " }).inStrip.rows)).toEqual(["ws-2"]);
    expect(ids(view({ query: "research-notes" }).inStrip.rows)).toEqual(["ws-2"]);
    const none = view({ query: "nothing like it" });
    expect(none.noMatch).toBe(true);
    expect(none.inStrip.count).toBe(0);
  });

  it("opens on what was picked, else on the project on screen, and marks its row", () => {
    expect(view().page?.id).toBe("ws-1");
    expect(view({ focus: "ws-3" }).page?.id).toBe("ws-3");
    expect(view({ focus: "ws-3" }).archived.rows.find((row) => row.id === "ws-3")?.selected).toBe(true);
    // Every project archived: nobody on screen, the first one opens.
    expect(view({ activeId: "" }).page?.id).toBe("ws-1");
    expect(projectsWindowView({ projects: [], activeId: "", query: "", focus: null, now: NOW }).page).toBeNull();
  });
});

describe("projectsWindowView — the page", () => {
  it("names a project in use and offers to archive or close it", () => {
    const page = view().page;
    expect(page).toMatchObject({
      name: "KeepDeck",
      initials: "KD",
      facts: "1 folder · 1 team",
      state: { kind: "in-use" },
      acts: { restore: false, archive: true, close: { disabled: false } },
    });
  });

  it("says of an archive that its agents are suspended and the rest kept — and that Restore wakes nobody", () => {
    const page = view({ focus: "ws-3" }).page;
    expect(page?.state).toEqual({
      kind: "archived",
      banner: "Archived 2d ago. Its agents are suspended; teams, worktrees, board and artifacts are kept.",
      owed: null,
    });
    expect(page?.acts).toEqual({ restore: true, archive: false, close: { disabled: false } });
  });

  it("says what an archive still owes", () => {
    const owing = makeProject("ws-5", "Owing", "/o", { at: HOURS(1), phase: "archived", warnings: { reaps: ["p1"], disarm: true } });
    const page = projectsWindowView({ projects: [owing], activeId: "", query: "", focus: "ws-5", now: NOW }).page;
    expect(page?.state).toMatchObject({
      owed: "1 agent did not stop cleanly; KeepDeck's files could not be taken out of its folders — tried again on the next launch.",
    });
  });

  it("gives a page its own fields: editable in use, kept as they are when archived", () => {
    expect(view().page?.fields).toEqual({
      editable: true,
      name: "KeepDeck",
      mark: "",
      worktreeBaseDir: null,
    });
    expect(view({ focus: "ws-3" }).page?.fields.editable).toBe(false);
  });

  it("will not close one still being archived, and says why", () => {
    const busy = makeProject("ws-6", "Busy", "/b", { at: HOURS(0), phase: "archiving" });
    const page = projectsWindowView({ projects: [busy], activeId: "", query: "", focus: null, now: NOW }).page;
    expect(page?.state.kind).toBe("archiving");
    expect(page?.acts.close).toEqual({ disabled: true, refusal: "It can be closed once the archive has stopped its agents." });
    expect(page?.acts.restore).toBe(true);
  });
});

describe("projectFolderGroups", () => {
  it("groups teams by recorded folder ID, attached path, or registered worktree source", () => {
    const kernel = { id: "kernel", path: "/projects/kernel" };
    const k0 = { id: "k0", path: "/projects/k0" };
    const notes = { id: "notes", path: "/projects/notes" };
    const checkoutPath = "/worktrees/kernel-k0";
    const project = makeProject("ws-kernel", "Kernel project", k0.path, undefined, {
      folders: [k0, kernel, notes],
      teams: [
        { id: "main-team", name: "Research", source: { folderId: kernel.id }, location: { kind: "attached", cwd: kernel.path } },
        { id: "legacy-team", name: "Kernel maintenance", location: { kind: "attached", cwd: kernel.path } },
        { id: "linked-team", name: "k0", location: { kind: "attached", cwd: checkoutPath } },
        // Its worktree was made after the list was read.
        {
          id: "moved-team", name: "UART", location: { kind: "attached", cwd: "/worktrees/uart", branch: "uart" },
          source: { folderId: kernel.id, registration: { checkout: "1:3", admin: "1:4" } },
        },
      ],
    });
    const { folders, other } = projectFolderGroups(project, [{
      source: kernel,
      checkout: { path: checkoutPath, branch: "k0", head: "beef", detached: false, locked: false, prunable: false, changed: 0 },
      claims: [{ kind: "team", team: "linked-team" }],
    }]);

    const memberships = Object.fromEntries(folders.map(({ id, path, teams }) => [
      id, { path, checkouts: Object.fromEntries(teams.map((team) => [team.id, team.path])) },
    ]));
    expect(memberships).toEqual({
      k0: { path: k0.path, checkouts: {} },
      kernel: {
        path: kernel.path,
        checkouts: { "main-team": kernel.path, "legacy-team": kernel.path, "linked-team": checkoutPath, "moved-team": "/worktrees/uart" },
      },
      notes: { path: notes.path, checkouts: {} },
    });
    expect(other).toEqual([]);
  });
});

describe("folderAddView", () => {
  const other = { id: "other", path: "/projects/other" };
  const added = { id: "added", path: "/projects/new" };

  it("puts the chosen folder on the project's row for that very path, and only that one", () => {
    const adding = { kind: "adding", path: "/projects/new/" } as const;
    // Another folder arriving meanwhile is not the chosen one.
    expect(folderAddView(adding, [other]).chosen).toMatchObject({ folderId: null, name: "new" });
    expect(folderAddView(adding, [other, added]).chosen).toMatchObject({ folderId: "added" });

    const refused = { kind: "answered", path: added.path, listed: true, outcome: { kind: "refused", refusal: { kind: "busy" } } } as const;
    expect(folderAddView(refused, [added]).chosen).toMatchObject({ folderId: "added", status: null });
    expect(folderAddView(refused, []).chosen).toBeNull();
  });
});
