// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import { useModalRouter } from "../useModalRouter";
import { tasksDoorsOf } from "./tasksDoors";
import { teamedWorkspaces } from "./testSupport";

const ON: Settings = { ...DEFAULT_SETTINGS, tasks: true };
const OFF: Settings = { ...DEFAULT_SETTINGS, tasks: false };

describe("the doors of Tasks", () => {
  let root: Root | null = null;
  const showPane = vi.fn();
  const openTask = vi.fn();
  const typeInto = vi.fn(async () => "taken" as const);
  afterEach(() => {
    act(() => root?.unmount());
    root = null;
  });

  /** The doors over the app's own router, on a deck whose workspace on
   * screen the way back moves. */
  function mount(settings: Settings | null) {
    let transactionOpen = false;
    const seen: { now: ReturnType<typeof useDoors> | null } = { now: null };
    function useDoors() {
      const [activeId, select] = useState<string | null>("ws-1");
      const router = useModalRouter({ transactionOpen });
      return { activeId, select, router, doors: tasksDoorsOf(settings, router, { workspaces: teamedWorkspaces(), activeId }, { selectWorkspace: select, showPane, typeInto, openTask }) };
    }
    function Probe() {
      seen.now = useDoors();
      return null;
    }
    root = createRoot(document.createElement("div"));
    const render = () => act(() => root?.render(createElement(Probe)));
    render();
    const now = () => present(seen.now, "the doors");
    /** A confirm came up over the dialog, or went. */
    const confirming = (open: boolean) => {
      transactionOpen = open;
      render();
    };
    return Object.assign(now, { confirming });
  }

  /** A notification of ws-2 clicked on ws-1, as the app carries it out. */
  const notified = (now: ReturnType<typeof mount>) =>
    act(() => {
      now().select("ws-2");
      now().router.openTasks(null, { from: "ws-1", to: "ws-2" });
    });

  it("leads back from a notification: Tasks closed, the first workspace on screen, no way back left", () => {
    const now = mount(ON);
    expect(now().doors.back).toBeNull();
    notified(now);
    expect(now().doors.back).toBe("keepdeck");
    // Not from under a confirm: Tasks would stay open over another workspace.
    now.confirming(true);
    act(() => now().doors.goBack());
    expect([now().router.tasksOpen, now().activeId]).toEqual([true, "ws-2"]);
    now.confirming(false);
    act(() => now().doors.goBack());
    expect(now().router.tasksOpen).toBe(false);
    expect(now().activeId).toBe("ws-1");
    expect(now().doors.back).toBeNull();
  });

  it("goes to an agent's pane with Tasks closed, and nowhere while Tasks cannot close", () => {
    const now = mount(ON);
    showPane.mockClear();
    act(() => now().router.openTasks());
    now.confirming(true);
    act(() => now().doors.panes.goTo("ws-1", "pane-2"));
    expect([now().router.tasksOpen, showPane.mock.calls]).toEqual([true, []]);
    now.confirming(false);
    act(() => now().doors.panes.goTo("ws-1", "pane-2"));
    expect(now().router.tasksOpen).toBe(false);
    expect(showPane).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-2");
  });

  it("goes from the Artifacts window to a task with that window closed, and nowhere while it cannot close", () => {
    const now = mount(ON);
    const toTask = () => act(() => present(now().doors.openFromArtifacts, "the row's door")("ws-1", "task-5"));
    act(() => void now().router.openArtifacts());
    now.confirming(true);
    toTask();
    expect(now().router).toMatchObject({ artifactsOpen: true, tasksOpen: false });
    now.confirming(false);
    toTask();
    expect(now().router).toMatchObject({ artifactsOpen: false, tasksOpen: true, tasksFocus: { workspaceId: "ws-1", taskId: "task-5" } });
  });

  it("goes from a pane's header to its agent's task expanded: that task is wanted, not the list", () => {
    const now = mount(ON);
    act(() => present(now().doors.openFromPane, "the header's door")("ws-1", "task-5"));
    expect(openTask).toHaveBeenCalledExactlyOnceWith("ws-1", "task-5", true);
  });

  it("offers none before the settings are in or while Tasks is off", () => {
    for (const settings of [null, OFF]) {
      expect(mount(settings)().doors).toMatchObject({ offered: false, open: null, openTeamBoard: null, openFromPane: null, openFromArtifacts: null });
      act(() => root?.unmount());
    }
  });

  it("opens Tasks, or a team's board", () => {
    const now = mount(ON);
    act(() => present(now().doors.open, "the bar's door")());
    expect(now().router).toMatchObject({ tasksOpen: true, tasksTarget: null });
    act(() => now().router.closeTasks());
    act(() => present(now().doors.openTeamBoard, "the line's door")("ws-1", "team-2"));
    expect(now().router).toMatchObject({ tasksOpen: true, tasksTarget: { workspaceId: "ws-1", teamId: "team-2" } });
  });
});
