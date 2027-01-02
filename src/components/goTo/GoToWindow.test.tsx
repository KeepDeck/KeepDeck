// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { SEARCH_DELAY_MS, appliedAs, boardRig, boardsShut, createDeckStore, teamedProjects, type DeckStore } from "../../app/testing";
import { heldAt, shownAt } from "../../presentation/tasks/published.test-support";
import { useDeck } from "../../app/useDeck";
import { useGoTo } from "../../app/useGoTo";
import { useModalRouter } from "../../app/useModalRouter";
import { findProject, openTeamOf } from "../../domain/deck";
import { deckState, teamedProject } from "../../domain/deck/reducer.testSupport";
import { GoToWindow } from "./GoToWindow";

/** The palette over a deck of two projects, held by the owner the app
 * mounts; the doors write the deck as the stage's writer does. */
describe("GoToWindow", () => {
  let root: Root;
  let store: DeckStore;
  let restore = () => {};
  let tasks = boardsShut();
  const showPane = vi.fn();
  const requestSuspendTeam = vi.fn();
  const resumeTeam = vi.fn();
  const teamActs = vi.fn<Parameters<typeof useGoTo>[0]["teamActs"]>(() => null);
  let runningTeams: Record<string, string[]>;
  const activateTeam = (projectId: string, teamId: string) => void store.dispatchAll([{ type: "selectProject", id: projectId }, { type: "openTeam", projectId, teamId }]);
  function Probe({ blocked }: { blocked: boolean }) {
    const deck = useDeck(store);
    const modal = useModalRouter({ transactionOpen: false });
    const active = findProject(deck.projects, deck.activeId);
    const openTeamId = (active && openTeamOf(active, deck.viewOf(deck.activeId))?.id) ?? null;
    const goTo = useGoTo({ deck, teamActs, requestSuspendTeam, openTeamId, runningTeams, markOf: () => "idle", modal, blocked: blocked || modal.anyDialogOpen, pushAlert: vi.fn(), doors: { activateTeam, showPane, resumeTeam, openTask: vi.fn(), selectProject: vi.fn() } });
    if (modal.tasksOpen) return createElement("output", null, modal.tasksFocus?.taskId);
    return goTo.window && createElement(GoToWindow, { ...goTo.window, tasks, recent: [] });
  }
  const draw = (blocked = false) => act(() => root.render(createElement(Probe, { blocked })));
  const field = () => document.querySelector<HTMLInputElement>(".palette__field");
  const key = (name: string, more: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...more });
    act(() => void (field() ?? document.body).dispatchEvent(event));
    return event;
  };
  // The Cyrillic letter of the same key.
  const cmdK = () => key("л", { code: "KeyK", metaKey: true });
  const onScreen = () => store.getSnapshot().activeId;
  const active = () => document.querySelector(".palette__item--active .palette__name")?.textContent;

  beforeEach(() => {
    installResizeObserver();
    restore = pinListViewport("palette__list", 400, 640, 34);
    tasks = boardsShut();
    showPane.mockClear();
    teamActs.mockReturnValue(null);
    requestSuspendTeam.mockClear();
    resumeTeam.mockClear();
    runningTeams = {
      api: ["a-lead"], docs: ["d-lead", "d-impl"], web: ["w-lead"],
      "team-1": ["pane-1", "pane-2", "pane-3"], "team-2": ["pane-5"], "team-r": ["pane-7"], "team-s": ["pane-9"],
    };
    store = createDeckStore(deckState({
      projects: [teamedProject("one", ["a-lead"], "api"), teamedProject("two", ["d-lead", "d-impl"], "docs"), teamedProject("three", ["w-lead"], "web")],
      activeId: "one",
      viewByProject: { one: { teamOpen: "api" } },
    }));
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    draw();
  });
  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  it("goes back to the team before by ⌘K and Enter, there and back, in whatever project it is", () => {
    act(() => activateTeam("three", "web"));
    cmdK();
    key("Enter");
    expect([onScreen(), field()]).toEqual(["one", null]);
    cmdK();
    key("Enter");
    expect(onScreen()).toBe("three");
  });

  it("looks inside a team by Command-Enter and comes back by the same chord, and there takes an agent to its pane", () => {
    cmdK();
    key("ArrowDown");
    const left = active();
    key("Enter", { metaKey: true });
    expect(document.querySelector(".palette__crumb")?.textContent).toBe(left);
    key("Enter", { metaKey: true });
    expect([document.querySelector(".palette__crumb"), active(), onScreen()]).toEqual([null, left, "one"]);
    key("Enter", { metaKey: true });
    key("Enter");
    expect(showPane.mock.calls).toEqual([["three", "w-lead"]]);
  });

  const type = (value: string) => act(() => {
    const input = present(field(), "the field");
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const click = (name: string) => act(() => {
    const button = [...document.querySelectorAll("button")].find((item) => (item.querySelector(".palette__name") ?? item).textContent === name);
    present(button, name).click();
  });
  const board = (rig: ReturnType<typeof boardRig>, projects = teamedProjects(), teamOpen?: string) => {
    tasks = rig.access;
    rig.publish(shownAt(4, 27));
    store = createDeckStore(deckState({ projects, activeId: "ws-1", viewByProject: teamOpen ? { "ws-1": { teamOpen } } : {} }));
    draw();
    cmdK();
  };

  it("cycles modes in either direction with the query and row intact, even when the board is offline", () => {
    cmdK();
    type("doc");
    expect(active()).toBe("docs");
    expect(document.querySelector(".palette__name mark")?.textContent).toBe("doc");
    key("Tab");
    expect(field()?.getAttribute("aria-label")).toBe("Tasks");
    key("Tab", { shiftKey: true });
    expect([field()?.value, active()]).toEqual(["doc", "docs"]);
    cmdK();
    expect(field()?.getAttribute("aria-label")).toBe("Tasks");
    click("Go to");
    key("Enter");
    expect(onScreen()).toBe("two");
  });

  it("uses the running teams across projects, keeping hidden teams' tasks and the toggle reachable", () => {
    runningTeams = { "team-1": ["pane-2"], "team-s": ["pane-9"] };
    const spaces = teamedProjects();
    for (const pane of spaces[0].panes) {
      if (pane.id === "pane-1" || pane.id === "pane-5") pane.idle = { reason: "suspended", at: "2026-07-25T10:00:00.000Z" };
    }
    board(boardRig(), spaces);
    const names = () => [...document.querySelectorAll(".palette__name")].map((item) => item.textContent);
    expect(names()).toContain("api");
    expect(names()).not.toContain("web");
    expect(names()).toContain("site");
    expect(names()).not.toContain("keepdeck");
    click("⌃Sshow all teams");
    expect(names()).toContain("keepdeck");
    expect(names()).toContain("web");
    expect(document.body.textContent).toContain("⌃Sonly running");
    key("ы", { ctrlKey: true, code: "KeyS" });
    expect(names()).not.toContain("web");
    type("6");
    expect(document.querySelector(".palette__key mark")?.textContent).toBe("6");
    key("Enter");
    expect(document.querySelector("output")?.textContent).toBe("task-6");
  });

  it("updates the list and the current team when the last running member exits", async () => {
    cmdK();
    expect(active()).toBe("docs");
    expect(document.body.textContent).toContain("Manage team…");
    runningTeams = { web: ["w-lead"] };
    draw();
    expect(active()).toBeUndefined();
    key("Enter");
    expect(onScreen()).toBe("one");
    expect(document.body.textContent).not.toContain("Manage team…");
    key("ArrowDown");
    expect(active()).toBe("web");
    type("docs");
    expect(active()).toBe("Show all teams");
    key("ы", { ctrlKey: true, code: "KeyS" });
    expect(field()?.value).toBe("docs");
    expect(document.body.textContent).toContain("d-lead");
    key("ы", { ctrlKey: true, code: "KeyS" });
    expect([field()?.value, active()]).toEqual(["docs", "Show all teams"]);
    await act(async () => {});
  });

  it("returns to the query without picking another team when the last visible member stops", async () => {
    runningTeams = { docs: ["d-impl"] };
    cmdK();
    type("doc");
    key("Enter", { metaKey: true });
    expect(document.querySelector(".palette__crumb")?.textContent).toBe("docs");
    expect(document.body.textContent).toContain("d-impl");
    expect(document.body.textContent).not.toContain("d-lead");
    runningTeams = {};
    draw();
    expect(field()?.value).toBe("doc");
    expect(document.body.textContent).toContain("This team has no running agents.");
    expect(document.body.textContent).toContain("⌃Sshow all teams");
    key("Enter");
    expect(onScreen()).toBe("one");
    key("ы", { ctrlKey: true, code: "KeyS" });
    expect(document.body.textContent).toContain("d-lead");
    await act(async () => {});
  });

  it("offers only lifecycle actions in Manage team and routes Suspend through confirmation", () => {
    teamActs.mockReturnValue({ suspend: { take: ["a-lead"], skip: [] }, resume: { take: [], skip: [] }, gates: null });
    cmdK();
    click("Manage team…");
    expect(document.body.textContent).not.toContain("Resume 1 stopped agent");
    click("Suspend team…");
    expect(field()).toBeNull();
    expect(requestSuspendTeam).toHaveBeenCalledWith("one", "api");
    teamActs.mockReturnValue({ suspend: { take: [], skip: [] }, resume: { take: ["a-lead"], skip: [] }, gates: null });
    cmdK();
    click("Manage team…");
    expect(document.body.textContent).not.toContain("Suspend team…");
    click("Resume 1 stopped agent");
    expect(resumeTeam).toHaveBeenCalledWith("one", "api");
    expect(field()).toBeNull();
  });

  it("also returns to Go to when Show agents was opened through Manage team", async () => {
    cmdK();
    click("Manage team…");
    click("Show agents");
    expect(document.body.textContent).toContain("a-lead");
    runningTeams = { docs: ["d-lead"] };
    draw();
    expect(document.body.textContent).toContain("⌃Sshow all teams");
    expect(document.body.textContent).toContain("This team has no running agents.");
    expect(active()).toBeUndefined();
    key("Enter");
    expect(onScreen()).toBe("one");
    await act(async () => {});
  });

  it("opens a fragment hit in the tracker from Go to and returns from management with the same chord", async () => {
    const { snapshot } = heldAt(4, 27);
    const task = present(snapshot.tasks.find((task) => task.head.id === "task-6"), "task 6").head;
    const search = vi.fn(async () => ({
      life: 4, version: 27, rev: 1,
      answer: { hits: [{ id: task.id, uid: task.uid, title: [], number: false, snippet: null }], more: false },
    }));
    board(boardRig({ paletteSearch: search }));
    type("agment");
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    expect(search).toHaveBeenCalledWith("ws-1", "agment", expect.objectContaining({ "team-2": "web" }));
    expect(active()).toContain(task.title);
    key("Enter", { metaKey: true });
    expect(document.querySelector(".palette__crumb")?.textContent).toBe(task.id);
    key("Enter", { metaKey: true });
    expect(field()?.value).toBe("agment");
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    expect(active()).toContain(task.title);
    key("Enter");
    expect(document.querySelector("output")?.textContent).toBe(task.id);
  });

  it("pages through task hits without mixing snapshots or dropping the query", async () => {
    const { snapshot } = heldAt(4, 27);
    const find = (id: string) => present(snapshot.tasks.find((task) => task.head.id === id), id).head;
    const rig = boardRig({
      paletteSearch: async (_project, _text, _teams, range) => {
        const head = find(range?.start ? "task-6" : "task-2");
        // An empty delta can leave the published board one version behind.
        return { life: 4, version: 28, rev: 1, answer: {
          hits: [{ id: head.id, uid: head.uid, number: false, title: [], snippet: null }],
          more: !range?.start, next: range?.start ? undefined : 65,
        } };
      },
    });
    board(rig);
    type("task-");
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    expect(active()).toBe(find("task-2").title);
    click("More tasks…");
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    expect([field()?.value, active()]).toEqual(["task-", find("task-6").title]);
    click("Previous tasks");
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    expect(active()).toBe(find("task-2").title);
    click("More tasks…");
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    act(() => rig.publish({ kind: "board", project: "ws-1", life: 4, version: 28, stage: { kind: "ready", board: snapshot } }));
    expect(document.body.textContent).not.toContain("Previous tasks");
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    expect(active()).toBeUndefined();
    key("Enter");
    expect(field()?.value).toBe("task-");
    expect(rig.intents).toEqual([]);
  });

  it("restarts without selecting a replacement when the next search reads a different snapshot", async () => {
    const { snapshot } = heldAt(4, 27);
    const search = vi.fn(async (_project: string, _text: string, _teams: Record<string, string>, range?: { start: number }) => {
      const head = snapshot.tasks[range?.start ? 1 : 0].head;
      return { life: 4, version: range?.start ? 29 : 28, rev: 1, answer: {
        hits: [{ id: head.id, uid: head.uid, number: false, title: [], snippet: null }],
        more: true, next: 65,
      } };
    });
    board(boardRig({ paletteSearch: search }));
    type("task-");
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    click("More tasks…");
    await act(() => new Promise((resolve) => setTimeout(resolve, 10)));
    await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
    expect(search.mock.calls.map((call) => call[3]?.start)).toEqual([undefined, 65, undefined]);
    expect(active()).toBeUndefined();
    expect(document.body.textContent).not.toContain("Previous tasks");
  });

  it("keeps the title separate from the destination search and sends only the confirmed assignment", async () => {
    const rig = boardRig({ intent: async () => ({ kind: "not-sent" }) });
    board(rig, teamedProjects(), "team-2");
    key("Tab");
    const names = () => [...document.querySelectorAll(".palette__name")].map((item) => item.textContent);
    expect(names().filter((name) => name === "New task…")).toHaveLength(1);
    type("Fix [CI]");
    click("New task “Fix [CI]”…");
    expect([field()?.value, active()]).toEqual(["", "web"]);
    expect(names()[1]).toBe("No team");
    type("api");
    key("Tab");
    type("web");
    key("Tab");
    expect([field()?.value, active()]).toEqual(["api", "api"]);
    key("Enter");
    expect(field()?.value).toBe("Fix [CI]");
    type("Fix [CI] today");
    key("Escape");
    expect([field()?.value, active()]).toEqual(["api", "api"]);
    key("Enter", { metaKey: true });
    expect(field()?.value).toBe("Fix [CI] today");
    click("New task “Fix [CI] today”…");
    click("No team");
    expect(field()?.value).toBe("Fix [CI] today");
    expect(rig.intents).toEqual([]);
    key("Enter");
    await act(async () => {});
    expect(rig.intents).toEqual([expect.objectContaining({
      kind: "create", task: expect.objectContaining({ title: "Fix [CI] today", assignment: "none" }),
    })]);
  });

  it("keeps the agent as assignee and refuses to retry on a replacement board", async () => {
    const rig = boardRig({ intent: async () => ({ kind: "not-sent" }) });
    board(rig);
    type("impl-1");
    key("Enter", { metaKey: true });
    click("New task…");
    expect(field()?.placeholder).toBe("Task title…");
    type("Check the roster");
    key("Enter");
    await act(async () => {});
    expect(rig.intents).toEqual([expect.objectContaining({
      kind: "create", task: expect.objectContaining({ teamId: "team-1", assignee: "impl-1" }),
    })]);
    act(() => rig.publish({ kind: "board", project: "ws-1", life: 5, version: 1, stage: { kind: "ready", board: heldAt(4, 27).snapshot } }));
    key("Enter");
    await act(async () => {});
    expect(rig.intents).toHaveLength(1);
  });

  it("preserves a parked title when a separate scoped search starts a different task", () => {
    board(boardRig());
    key("Tab");
    click("New task…");
    click("api");
    type("Draft 1");
    key("Tab");
    type("web");
    key("Enter", { metaKey: true });
    click("Manage team…");
    click("Show tasks");
    type("search");
    click("New task “search”…");
    expect(field()?.value).toBe("search");
    type("Draft 2");
    key("Tab");
    key("Tab");
    expect([field()?.placeholder, field()?.value]).toEqual(["Task title…", "Draft 2"]);
    key("Escape");
    key("Escape");
    key("Tab");
    expect([field()?.placeholder, field()?.value]).toEqual(["Task title…", "Draft 1"]);
  });

  it("keeps a new title while searching and looking inside a team in Go to", () => {
    board(boardRig());
    key("Tab");
    click("New task…");
    click("api");
    type("Keep this draft");
    key("Tab");
    type("web");
    key("ы", { ctrlKey: true, code: "KeyS" });
    key("Enter", { metaKey: true });
    expect(document.querySelector(".palette__crumb")?.textContent).toBe("web");
    key("Tab");
    expect([field()?.placeholder, field()?.value]).toEqual(["Task title…", "Keep this draft"]);
  });

  it("creates a project task from the deck even before a team exists", async () => {
    const rig = boardRig({ intent: async () => ({ kind: "not-sent" }) });
    const [project] = teamedProjects();
    board(rig, [{ ...project, teams: [], panes: [] }]);
    key("Tab");
    click("New task…");
    expect(document.querySelector(".palette__crumb")?.textContent).toBe("No team");
    type("Plan the project");
    key("Enter");
    await act(async () => {});
    const [op] = rig.intents;
    expect(op).toMatchObject({ kind: "create", task: { title: "Plan the project", assignment: "none" } });
    if (op.kind === "create") {
      expect(op.task.teamId).toBeUndefined();
      expect(op.task.assignee).toBeUndefined();
    }
  });

  it("sends a new task once and keeps its title after refusal", async () => {
    const rig = boardRig({ intent: async () => ({ kind: "not-sent" }) });
    board(rig);
    key("Tab");
    click("New task…");
    click("api");
    type("Check [C++]");
    key("Enter");
    key("Enter");
    await act(async () => {});
    expect(rig.intents).toEqual([expect.objectContaining({
      kind: "create", task: expect.objectContaining({ title: "Check [C++]", teamId: "team-1" }),
    })]);
    expect(field()?.value).toBe("Check [C++]");
    expect(document.querySelector(".palette__note")?.textContent).toBeTruthy();
    key("Tab");
    type("6");
    key("Enter", { metaKey: true });
    expect(document.querySelector(".palette__crumb")?.textContent).toBe("task-6");
    key("Tab");
    key("Tab");
    expect([field()?.placeholder, field()?.value]).toEqual(["Task title…", "Check [C++]"]);
  });

  it.each(["cancel", "create"])("does not restore a team draft after %s", async (action) => {
    const { snapshot } = heldAt(4, 27);
    const task = present(snapshot.tasks.find((item) => item.head.id === "task-6"), "task in web");
    const rig = boardRig({ intent: async () => appliedAs("task-10", { ...task, head: { ...task.head, uid: "uid-new" } }) });
    board(rig);
    key("Tab");
    click("New task…");
    click("api");
    type("Draft for web");
    key("Tab");
    type("web");
    key("Enter", { metaKey: true });
    click("Manage team…");
    click("New task…");
    expect(field()?.value).toBe("Draft for web");
    key("Tab");
    key("Tab");
    if (action === "create") {
      key("Enter");
      await act(async () => {});
      expect(document.querySelector(".palette__scope")?.textContent).toContain(" · web");
      expect(rig.intents).toEqual([expect.objectContaining({
        kind: "create", task: expect.objectContaining({ title: "Draft for web", teamId: "team-2" }),
      })]);
    }
    key("Escape");
    expect(field()?.placeholder).toBe("Manage team…");
    key("Tab");
    expect(field()?.placeholder).toBe("Find a task or create one…");
    key("Enter");
    await act(async () => {});
    expect(rig.intents).toHaveLength(action === "create" ? 1 : 0);
  });

  it("assigns from the deck with the selected task identity and its own team's roster", async () => {
    const { snapshot } = heldAt(4, 27);
    const task = present(snapshot.tasks.find((task) => task.head.id === "task-6"), "task 6");
    const changed = { ...task, head: { ...task.head, assignee: "lead", assignmentV: task.head.assignmentV + 1 } };
    const rig = boardRig({ intent: async () => appliedAs(task.head.id, changed) });
    const submit = vi.spyOn(rig.access.doors, "intent");
    board(rig);
    type("6");
    key("Enter", { metaKey: true });
    click("Assignee…");
    click("lead");
    await act(async () => {});
    expect(submit).toHaveBeenCalledWith(expect.anything(), expect.anything(), ["lead"],
      expect.objectContaining({ kind: "change", id: "task-6", expectedAssignmentV: 0 }),
      { life: 4, uid: task.head.uid, teamId: "team-2" });
    const tasks = snapshot.tasks.map((item) => item === task ? changed : item);
    act(() => rig.publish({ kind: "board", project: "ws-1", life: 4, version: 28, stage: { kind: "ready", board: { ...snapshot, tasks } } }));
    expect(document.querySelector(".palette__crumb")?.textContent).toBe(task.head.id);
    expect(document.querySelector("output")).toBeNull();
  });

  it("discards a saved role selection if the task changes teams while in Go to", async () => {
    const rig = boardRig();
    board(rig);
    key("Tab");
    type("6");
    click("Assignee…");
    type("lead");
    expect(active()).toBe("lead");
    key("Tab");
    const { snapshot } = heldAt(4, 27);
    const tasks = snapshot.tasks.map((task) => task.head.id === "task-6"
      ? { ...task, head: { ...task.head, teamId: "team-1", assignmentV: task.head.assignmentV + 1 } }
      : task);
    act(() => rig.publish({ kind: "board", project: "ws-1", life: 4, version: 28, stage: { kind: "ready", board: { ...snapshot, tasks } } }));
    key("Tab");
    key("Enter");
    await act(async () => {});
    expect(rig.intents).toEqual([]);
    expect(active()).toBeUndefined();
  });

  it("does nothing under a modal window, and leaves the keys to it", async () => {
    draw(true);
    expect([cmdK().defaultPrevented, field()]).toEqual([false, null]);
    draw(false);
    expect([cmdK().defaultPrevented, field() !== null]).toEqual([true, true]);
    await act(async () => {});
  });
});
