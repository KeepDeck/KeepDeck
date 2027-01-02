import { describe, expect, it } from "vitest";
import type { DeckAction, DeckState, Pane, Project, ProjectView } from "../../domain/deck";
import { deckState, team, teamedProject } from "../../domain/deck/reducer.testSupport";
import { shownSelection } from "./onStage";
import { deckTransition } from "./selection";

const AT = "2026-12-15T10:00:00.000Z";

const seed = (count: number): Pane[] =>
  Array.from({ length: count }, (_, index) => ({
    id: `pane-${index + 1}`,
    agentType: "claude",
    team: { roleId: null, teamId: "team-1", role: `r${index + 1}` },
  }));

describe("shownSelection — the selection kept among the panes the stage shows", () => {
  const panes = seed(3);

  it("keeps a stored selection the stage shows", () => {
    expect(shownSelection(panes, { select: "pane-2" }, false)).toBe("pane-2");
    expect(shownSelection(panes, { select: "pane-2" }, true)).toBe("pane-2");
  });

  it("gives a place the person lands on its first pane shown, and leaves none as none anywhere else", () => {
    expect(shownSelection(panes, { minimized: ["pane-1"] }, true)).toBe("pane-2");
    expect(shownSelection(panes, { minimized: ["pane-1"] }, false)).toBeUndefined();
  });

  it("moves a selection the stage does not show to its first pane shown — hidden for either reason, gone, or behind a maximize", () => {
    expect(shownSelection(panes, { select: "pane-1", minimized: ["pane-1"] }, false)).toBe("pane-2");
    expect(shownSelection(panes, { select: "pane-1", suspendedTray: ["pane-1", "pane-2"] }, false)).toBe("pane-3");
    expect(shownSelection(panes, { select: "pane-9" }, false)).toBe("pane-1");
    // Behind pane-3's maximize, pane-1 is not shown: the maximize is.
    expect(shownSelection(panes, { select: "pane-1", focus: ["pane-3"] }, false)).toBe("pane-3");
  });

  it("clears a selection when the stage shows no pane — every one hidden, or a team with none", () => {
    expect(shownSelection(panes, { select: "pane-1", minimized: ["pane-1", "pane-2", "pane-3"] }, true)).toBeUndefined();
    expect(shownSelection([], { select: "pane-1" }, true)).toBeUndefined();
  });

  it("counts a pane on loan to its grid's maximize as shown, and a pane only hidden as not", () => {
    const loan = { select: "pane-2", focus: ["pane-2"], minimized: ["pane-2"] };
    expect(shownSelection(panes, loan, false)).toBe("pane-2");
    expect(shownSelection(panes, { ...loan, focus: undefined }, false)).toBe("pane-1");
  });
});

/** Two teams on `a`: a-1 on team-1; a-2, a-3 and a-4 on team-2 — three,
 * so a maximize on team-2 still stands with one of them off the grid. */
const twoTeams = (): Project => ({
  ...teamedProject("a", []),
  teams: [team("team-1"), team("team-2")],
  panes: [
    { id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "a-2", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
    { id: "a-3", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "impl-1" } },
    { id: "a-4", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "impl-2" } },
  ],
});

/** `a` — `twoTeams` — on screen in `view`, beside `b`, with team-1 open
 * on it and b-1 selected. */
const deckOn = (view: ProjectView): DeckState =>
  deckState({
    projects: [twoTeams(), teamedProject("b", ["b-1"])],
    activeId: "a",
    viewByProject: { a: view, b: { teamOpen: "team-1", select: "b-1" } },
  });

/** What `a`'s selection is once `actions` are taken, in order. */
const selectedAfter = (start: DeckState, ...actions: DeckAction[]): string | undefined =>
  actions.reduce(deckTransition, start).viewByProject.a?.select;

const ON_TEAM_2 = { teamOpen: "team-2" };

describe("deckTransition — the deck's transition with its selection settled in the same change", () => {
  it("lands the highlight on the first member shown when a team opens: kept where it is shown, never behind the team's maximize", () => {
    const open = { type: "openTeam", projectId: "a", teamId: "team-2" } as const;
    // a-1 is another team's: the first of team-2 shown.
    expect(selectedAfter(deckOn({ teamOpen: "team-1", select: "a-1" }), open)).toBe("a-2");
    expect(selectedAfter(deckOn({ select: "a-3" }), open)).toBe("a-3");
    expect(selectedAfter(deckOn({ minimized: ["a-2"] }), open)).toBe("a-3");
    // Team-2's maximize, kept while team-1 was open, comes back with it.
    expect(selectedAfter(deckOn({ select: "a-2", focus: ["a-4"] }), open)).toBe("a-4");
    // Opened again, though open already: the landing is the person's all the same.
    expect(selectedAfter(deckOn(ON_TEAM_2), open)).toBe("a-2");
  });

  it("gives a project put on screen its first pane shown when it had none — and nothing at its cards", () => {
    const start = (a: ProjectView) => ({ ...deckOn(a), activeId: "b" });
    const select = { type: "selectProject", id: "a" } as const;
    expect(selectedAfter(start({ ...ON_TEAM_2, minimized: ["a-2"] }), select)).toBe("a-3");
    expect(selectedAfter(start({ ...ON_TEAM_2, select: "a-4" }), select)).toBe("a-4");
    // A selection a hand left behind a maximize moves to the maximize.
    expect(selectedAfter(start({ ...ON_TEAM_2, select: "a-2", focus: ["a-3"] }), select)).toBe("a-3");
    expect(selectedAfter(start({ select: "a-2" }), select)).toBeUndefined();
  });

  it("settles the project each project transition puts on screen, and leaves an archived one's view whole", () => {
    const start = { ...deckOn({ ...ON_TEAM_2, select: "a-2" }), viewByProject: { a: { ...ON_TEAM_2, select: "a-2" }, b: { teamOpen: "team-1" } } };
    // b, on screen once a closes or goes to the archive: its first pane.
    expect(deckTransition(start, { type: "closeProject", id: "a", at: AT }).viewByProject.b?.select).toBe("b-1");
    const archived = deckTransition(start, { type: "archiveProject", id: "a", at: AT, panes: [] });
    expect([archived.viewByProject.a, archived.viewByProject.b?.select]).toEqual([{ ...ON_TEAM_2, select: "a-2" }, "b-1"]);
    // Back from the archive, behind a maximize set while it was away.
    const away = { ...archived, viewByProject: { ...archived.viewByProject, a: { ...ON_TEAM_2, select: "a-2", focus: ["a-3"] } } };
    expect(selectedAfter(away, { type: "restoreProject", id: "a" })).toBe("a-3");
    // A project created opens at its cards: nothing to highlight.
    const created = deckTransition(start, { type: "createProject", project: teamedProject("c", ["c-1"]), at: AT });
    expect([created.activeId, created.viewByProject.c]).toEqual(["c", undefined]);
  });

  it("moves the highlight off a pane closed to the first member shown — none when only hidden members are left, never another team's", () => {
    const close = (paneId: string) => ({ type: "closeAgent", projectId: "a", paneId, at: AT }) as const;
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-2", minimized: ["a-3"] }), close("a-2"))).toBe("a-4");
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-2", minimized: ["a-3", "a-4"] }), close("a-2"))).toBeUndefined();
    expect(selectedAfter(deckOn({ teamOpen: "team-1", select: "a-1" }), close("a-1"))).toBeUndefined();
    // A highlight left behind a maximize moves to it when another closes.
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-2", focus: ["a-3"] }), close("a-4"))).toBe("a-3");
    // None stays none.
    expect(selectedAfter(deckOn(ON_TEAM_2), close("a-2"))).toBeUndefined();
  });

  it("moves the highlight off a pane hidden — minimized or put on the tray — to the first shown, and leaves none as none", () => {
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-2" }), { type: "toggleMinimize", projectId: "a", paneId: "a-2" })).toBe("a-3");
    expect(selectedAfter(deckOn(ON_TEAM_2), { type: "toggleMinimize", projectId: "a", paneId: "a-2" })).toBeUndefined();
    // A pane minimized while maximized ends its maximize: the others show.
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-3", focus: ["a-3"] }), { type: "toggleMinimize", projectId: "a", paneId: "a-3" })).toBe("a-2");
    // To the tray, against both hidden lists: with nothing left shown, none.
    const tray = [
      { type: "suspendPanes", projectId: "a", paneIds: ["a-4"], at: AT },
      { type: "moveSuspendedToTray", projectId: "a", paneId: "a-4" },
    ] as const;
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-4", minimized: ["a-2"] }), ...tray)).toBe("a-3");
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-4", minimized: ["a-2", "a-3"] }), ...tray)).toBeUndefined();
  });

  it("moves the highlight to the maximize taken over it, off a loan the maximize given back ends, and leaves one still shown", () => {
    const flip = (paneId: string) => ({ type: "toggleFocus", projectId: "a", paneId }) as const;
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-2" }), flip("a-3"))).toBe("a-3");
    // a-3 on loan to its own maximize: given back, it goes to the shelf.
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-3", focus: ["a-3"], minimized: ["a-3"] }), flip("a-3"))).toBe("a-2");
    expect(selectedAfter(deckOn({ ...ON_TEAM_2, select: "a-3", focus: ["a-3"] }), flip("a-3"))).toBe("a-3");
    expect(selectedAfter(deckOn(ON_TEAM_2), flip("a-3"))).toBeUndefined();
  });

  it("keeps the selection a step wrote before the transition that shows it — a pane highlighted while still minimized, then brought back", () => {
    // A step may highlight a pane still minimized, then bring it back.
    const start = deckOn({ ...ON_TEAM_2, minimized: ["a-3"] });
    expect(selectedAfter(start, { type: "selectPane", projectId: "a", paneId: "a-3" })).toBe("a-3");
    expect(selectedAfter(start, { type: "selectPane", projectId: "a", paneId: "a-3" }, { type: "toggleMinimize", projectId: "a", paneId: "a-3" })).toBe("a-3");
  });

  it("leaves the selection where it stood when a pane comes back off the shelf — as an Undo brings panes back without the keyboard", () => {
    // a-2 highlighted under a-4's maximize: a-3 back on the grid moves it nowhere.
    const start = deckOn({ ...ON_TEAM_2, select: "a-2", focus: ["a-4"], minimized: ["a-3"] });
    expect(selectedAfter(start, { type: "toggleMinimize", projectId: "a", paneId: "a-3" })).toBe("a-2");
  });

  it("hands the same state back for a transition that changed nothing — a refused landing writes no selection", () => {
    const start = deckOn({ ...ON_TEAM_2, select: "a-2" });
    expect(deckTransition(start, { type: "selectPane", projectId: "a", paneId: "a-2" })).toBe(start);
    // Nothing selected on team-2: a team that is not there, a project
    // that is not, or one already there, refused — none settles a's.
    const bare = deckOn(ON_TEAM_2);
    expect(deckTransition(bare, { type: "openTeam", projectId: "a", teamId: "team-9" })).toBe(bare);
    const archived = { ...bare, projects: bare.projects.map((project) => (project.id === "b" ? { ...project, archived: { at: AT, phase: "archived" as const } } : project)) };
    expect(deckTransition(archived, { type: "selectProject", id: "b" })).toBe(archived);
    expect(deckTransition(bare, { type: "createProject", project: teamedProject("b", ["b-1"]), at: AT })).toBe(bare);
  });
});
