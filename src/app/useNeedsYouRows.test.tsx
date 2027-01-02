// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { teamedProject } from "../domain/deck/reducer.testSupport";
import type { PaneActivity } from "../domain/status";
import type { NeedsYouRow } from "../presentation/needsYouView";
import type { BoardView, HeldBoard } from "../presentation/tasks/boardView";
import { heldAt, LAST_LIFE } from "../presentation/tasks/published.test-support";
import { useNeedsYouRows } from "./useNeedsYouRows";

const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const PROJECTS = [teamedProject("ws-1", ["p1"]), teamedProject("ws-2", ["p2"])];
const waiting: PaneActivity = { state: "waiting", since: 1, reason: "permission" };
const ACTIVITIES = new Map([["p1", waiting], ["p2", waiting]]);
const AGENTS = [{ id: "claude", label: "Claude" }];

/** The board with task-2 in p1's hands, under `title`. */
const holding = (title: string): HeldBoard => ({
  ...board,
  tasks: Object.fromEntries(
    Object.entries(board.tasks).map(([uid, task]) => [
      uid,
      { ...task, head: { ...task.head, ...(task.head.id === "task-2" ? { teamId: "team-1", assignee: "p1", status: "in-progress" as const, title } : { assignee: null }) } },
    ]),
  ),
});
const viewOf = (held: HeldBoard): BoardView => ({ project: "ws-1", life: LAST_LIFE.life, version: LAST_LIFE.version, stage: { kind: "ready", board: held } });

describe("useNeedsYouRows", () => {
  let root: Root;
  let drawn: (readonly NeedsYouRow[])[];
  let views: Record<string, BoardView>;
  let listeners: Set<() => void>;
  const watch = vi.fn(() => () => {});

  beforeEach(() => {
    drawn = [];
    views = {};
    listeners = new Set();
    watch.mockClear();
    root = createRoot(document.createElement("div"));
    const feed = {
      view: (project: string) => views[project] ?? null,
      subscribe: (listener: () => void) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      watch,
    };
    function Probe() {
      drawn.push(useNeedsYouRows(feed, PROJECTS, ACTIVITIES, AGENTS));
      return null;
    }
    act(() => root.render(createElement(Probe)));
  });
  afterEach(() => act(() => root.unmount()));

  const published = (held: HeldBoard) =>
    act(() => {
      views["ws-1"] = viewOf(held);
      for (const listener of listeners) listener();
    });
  const said = () => drawn[drawn.length - 1].map((row) => row.about);

  it("names a task once the board is held, and opens no board for it", () => {
    expect(said()).toEqual(["ws-1 · team-1 · p1", "ws-2 · team-1 · p2"]);
    published(holding("Fix it"));
    expect(said()).toEqual(["task-2 · ws-1 · team-1 · p1", "ws-2 · team-1 · p2"]);
    expect(watch).not.toHaveBeenCalled();
  });

  it("draws again only for a change a row says", () => {
    published(holding("Fix it"));
    const times = drawn.length;
    // A new board, and nothing in it is a row's.
    published(holding("Fix it"));
    expect(drawn).toHaveLength(times);
    published(holding("Fix it well"));
    expect(drawn).toHaveLength(times + 1);
  });
});
