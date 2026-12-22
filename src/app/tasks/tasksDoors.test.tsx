// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import { useModalRouter } from "../useModalRouter";
import { tasksDoorsOf } from "./tasksDoors";
import { teamedWorkspaces } from "./testSupport";

const ON: Settings = { ...DEFAULT_SETTINGS, tasks: true };

describe("the doors of Tasks", () => {
  let root: Root | null = null;
  afterEach(() => {
    act(() => root?.unmount());
    root = null;
  });

  /** The doors over the app's own router, on a deck whose workspace on
   * screen the way back moves. */
  function mount(settings: Settings | null, transactionOpen = false) {
    const seen: { now: ReturnType<typeof useDoors> | null } = { now: null };
    function useDoors() {
      const [activeId, select] = useState<string | null>("ws-1");
      const router = useModalRouter({ transactionOpen });
      return { activeId, select, router, doors: tasksDoorsOf(settings, router, { workspaces: teamedWorkspaces(), activeId }, select) };
    }
    function Probe() {
      seen.now = useDoors();
      return null;
    }
    root = createRoot(document.createElement("div"));
    act(() => root?.render(createElement(Probe)));
    return () => present(seen.now, "the doors");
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
    act(() => now().doors.goBack());
    expect(now().router.tasksOpen).toBe(false);
    expect(now().activeId).toBe("ws-1");
    expect(now().doors.back).toBeNull();
  });

  it("offers none before the settings are in or while Tasks is off", () => {
    for (const settings of [null, DEFAULT_SETTINGS]) {
      expect(mount(settings)().doors).toMatchObject({ offered: false, open: null, openTeam: null });
      act(() => root?.unmount());
    }
  });

  it("opens Tasks, or a team's board", () => {
    const now = mount(ON);
    act(() => present(now().doors.open, "the bar's door")());
    expect(now().router).toMatchObject({ tasksOpen: true, tasksTarget: null });
    act(() => now().router.closeTasks());
    act(() => present(now().doors.openTeam, "the line's door")("ws-1", "team-2"));
    expect(now().router).toMatchObject({ tasksOpen: true, tasksTarget: { workspaceId: "ws-1", teamId: "team-2" } });
  });
});
