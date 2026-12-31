// @vitest-environment happy-dom
import { act, createElement, Profiler } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentStatusEvent } from "@keepdeck/plugin-api";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import {
  boardRig,
  createAgentStatusTracker,
  createStageGesture,
  createStageMeasure,
  frameDoor,
  shownFrame,
  trackDoor,
  zonesDoor,
  type StageGesture,
} from "../app/testing";

/** The tracker the panes under DeckStage read activity from. A mutable
 * binding so the frames describe can report live activity; that describe
 * takes a fresh instance in its beforeEach AND restores a clean one in
 * afterEach, so the frame-agnostic describes never observe reported edges
 * whatever order they run in. */
let statusTracker = createAgentStatusTracker();

vi.mock("./agent/AgentTerminal", () => ({
  AgentTerminal: vi.fn(() => null),
}));
// The real pane, its props recorded: the place a tile is given is CSS the
// test DOM will not hold — it drops a `left` it cannot resolve, and a line
// is resolved only in a laid-out box.
vi.mock("./agent/AgentPane", async (importOriginal) => {
  const real = await importOriginal<typeof AgentPaneModule>();
  return { ...real, AgentPane: vi.fn(real.AgentPane) };
});
// The real handle, its props recorded: where it stands is CSS the test DOM
// will not hold either.
vi.mock("./deck/Divider", async (importOriginal) => {
  const real = await importOriginal<typeof DividerModule>();
  return { ...real, Divider: vi.fn(real.Divider) };
});
vi.mock("./deck/Corner", async (importOriginal) => {
  const real = await importOriginal<typeof CornerModule>();
  return { ...real, Corner: vi.fn(real.Corner) };
});

// A pane READS its process state from the session registry; stand in for it so
// a test can kill one pane's process without spawning anything.
const sessions = vi.hoisted(() => {
  const NONE = { kind: "none" };
  const states = new Map<string, { kind: string; code?: number | null }>();
  const listeners = new Set<() => void>();
  const notify = () => {
    for (const listener of [...listeners]) listener();
  };
  return {
    read: (paneId: string) => states.get(paneId) ?? NONE,
    exit(paneId: string, code: number | null) {
      states.set(paneId, { kind: "exited", code });
      notify();
    },
    reset() {
      states.clear();
      notify();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
});
vi.mock("../app/usePaneSessionState", async () => {
  const { useCallback, useSyncExternalStore } = await import("react");
  return {
    usePaneSessionState: (paneId: string) => {
      const read = useCallback(() => sessions.read(paneId), [paneId]);
      return useSyncExternalStore(sessions.subscribe, read, read);
    },
  };
});

/** The empty team's list, as the stage hands it over: its own suite
 * covers what it does with it. */
interface TeamSessionsFakeProps {
  cwd: string;
  onContinue(mode: "resume" | "fork", record: SessionHandle, role: string): void;
}
function isTeamSessionsFakeProps(value: unknown): value is TeamSessionsFakeProps {
  return (
    typeof value === "object" &&
    value !== null &&
    "onContinue" in value &&
    typeof value.onContinue === "function"
  );
}
const teamSessions = vi.hoisted(() => ({
  props: null as null | TeamSessionsFakeProps,
  mounts: 0,
}));
vi.mock("./deck/TeamSessions", async () => {
  const { useEffect } = await import("react");
  return {
    TeamSessions: (props: TeamSessionsFakeProps) => {
      teamSessions.props = props;
      useEffect(() => {
        teamSessions.mounts += 1;
      }, []);
      return null;
    },
  };
});

/** The role catalog's answers to the stage's asks: whether a blocked pane's
 * role comes along is Rust's, so a test says what the catalog answered. */
const carried = vi.hoisted(() => ({ byPane: new Map<string, unknown>() }));
vi.mock("../app/useRosterAnswers", () => ({ useCarried: () => carried.byPane }));
// The catalog the page holds: the one KeepDeck ships.
vi.mock("../app/useRoleCatalog", async () => {
  const { shipped } = await import("../ipc/generated/roles/catalogExamples");
  return { useRoleCatalog: () => shipped };
});

import { AgentTerminal } from "./agent/AgentTerminal";
import { AgentPane } from "./agent/AgentPane";
import type * as AgentPaneModule from "./agent/AgentPane";
import { Corner } from "./deck/Corner";
import type * as CornerModule from "./deck/Corner";
import { Divider } from "./deck/Divider";
import type * as DividerModule from "./deck/Divider";
import { CORNER_WORDS, DIVIDER_WORDS } from "../presentation/arrangementWords";
import { cornerPlaces, dividerStyle } from "../presentation/stage/stageCss";
import { pointerEvent } from "../ui/dragManager.test-support";
import type { Divider as DividerAt } from "../ipc/generated/arrangement/Divider";
import { NO_TEAMS_WORD } from "../presentation/stageView";
import { SHAPE_WORDS } from "../presentation/arrangementWords";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import { present } from "@keepdeck/plugin-api/testing";
import { DOUBLE_CLICK_WINDOW_MS } from "../ui/useSingleClick";
import { statusEdge } from "../testing/values.test-support";
import type { SessionHandle } from "../domain/journal";
import type { Workspace, WorkspaceView } from "../domain/deck";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import { askOf } from "../presentation/stage/frameKey";
import { paintsNothing } from "../styles/testSupport";
import {
  deckStageCallbacks,
  liveRestart,
  deckStageProps,
  mountStage,
  stageElement,
  type DeckStageOverrides,
} from "./DeckStage.testSupport";
import { LAST_LIFE, shownAt } from "../presentation/tasks/published.test-support";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { ShapeAsk } from "../presentation/stage/afterShape";

/** A team on the workspace root: what every fixture pane is on, since the
 * stage lays out the OPEN team's members and nothing else. */
const team = (id: string, cwd: string) => ({
  id,
  name: id,
  location: { kind: "attached" as const, cwd },
});
const on = (teamId: string, role: string) => ({ team: { roleId: null, teamId, role } });

const workspaces = [
  {
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "Workspace",
    cwd: "/repo",
    worktreeBaseDir: null,
    teams: [team("team-1", "/repo")],
    panes: [
      {
        id: "pane-1",
        agentType: "codex",
        session: { id: "session-1", boundAt: "2026-07-11T00:00:00Z" },
        ...on("team-1", "lead"),
      },
      { id: "pane-2", agentType: "codex", ...on("team-1", "impl-1") },
    ],
  },
];

const twoWorkspaces = [
  ...workspaces,
  {
    id: "ws-2",
    instance: createWorkspaceInstance(),
    name: "Second workspace",
    cwd: "/repo-2",
    worktreeBaseDir: null,
    teams: [team("team-2", "/repo-2")],
    panes: [
      { id: "pane-3", agentType: "codex", ...on("team-2", "lead") },
      { id: "pane-4", agentType: "codex", ...on("team-2", "impl-1") },
    ],
  },
];

/** Each fixture workspace with its one team open — the level every case
 * below plays on unless it says otherwise (`teamOpen: undefined` for the
 * cards). Merged UNDER a case's own view, so a case that sets a minimize
 * or a spotlight still has the team open. */
const OPEN: Record<string, { teamOpen: string }> = {
  "ws-1": { teamOpen: "team-1" },
  "ws-2": { teamOpen: "team-2" },
};
const openView = (viewByWs: Record<string, Record<string, unknown>> = {}) =>
  Object.fromEntries(
    [...new Set([...Object.keys(OPEN), ...Object.keys(viewByWs)])].map((wsId) => [
      wsId,
      { ...OPEN[wsId], ...viewByWs[wsId] },
    ]),
  );

const callbacks = deckStageCallbacks();

const props = (overrides: DeckStageOverrides = {}) =>
  deckStageProps(callbacks, {
    workspaces,
    specByPane: {
      "pane-1": { command: "codex", args: [], env: [] },
      "pane-2": { command: "codex", args: [], env: [] },
    },
    ...overrides,
    viewByWs: openView(overrides.viewByWs),
  });

function terminalProps(paneId: string) {
  const call = [...vi.mocked(AgentTerminal).mock.calls]
    .reverse()
    .find(([terminal]) => terminal.paneId === paneId);
  if (!call) throw new Error(`Terminal ${paneId} was not rendered`);
  return call[0];
}

/** The props `paneId`'s pane was last rendered with. */
function paneProps(paneId: string) {
  const call = [...vi.mocked(AgentPane).mock.calls].reverse().find(([pane]) => pane.paneId === paneId);
  if (!call) throw new Error(`Pane ${paneId} was not rendered`);
  return call[0];
}

/** What the shelf says, row by row, as a person reads it: happy-dom
 * reports zero widths, so the row draws no chip and every one is in the +N
 * popover — each run's words, then its chips' titles. */
function shelfRows(): (string | null)[] {
  act(() => present(document.querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the +N trigger").click());
  const list = present(document.querySelector("[role='dialog'] .minimized-overflow__list"), "the popover's list");
  const rows = [...list.children].map((row) =>
    row.classList.contains("deck__tray-reason") ? row.textContent : (row.querySelector(".minimized__title")?.textContent ?? null),
  );
  // Closed again, as it was.
  act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
  return rows;
}

// A death recorded by one test is not a fact about the next one.
afterEach(() => sessions.reset());

describe("DeckStage — exited agents across layouts", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
    for (const callback of Object.values(callbacks)) callback.mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  it("names each agent's task from the board of the workspace on screen, and opens no other's", () => {
    const { access, feed, publish } = boardRig();
    const watch = vi.spyOn(feed, "watch");
    feed.opened();
    const stage = (over: DeckStageOverrides) =>
      act(() => root.render(stageElement(props({ workspaces: twoWorkspaces, ...over }), statusTracker, undefined, access)));
    stage({});
    // team-1's impl-1 is held up on task-4.
    act(() => publish(shownAt(LAST_LIFE.life, LAST_LIFE.version)));
    expect(paneProps("pane-2").task?.id).toBe("task-4");
    expect(paneProps("pane-1").task).toBeNull();
    expect(watch.mock.calls).toEqual([["ws-1"]]);
    paneProps("pane-2").onOpenTask?.("task-4");
    expect(callbacks.onOpenTask).toHaveBeenCalledExactlyOnceWith("ws-1", "task-4");
    // Another workspace on screen: its board, and no longer the first's.
    stage({ activeId: "ws-2" });
    expect(paneProps("pane-2").task).toBeNull();
    expect(watch.mock.calls).toEqual([["ws-1"], ["ws-2"]]);
  });

  it("forwards global keyboard-focus eligibility to terminal panes", () => {
    render({ keyboardFocusEnabled: false, selectedPaneId: "pane-1" });

    expect(terminalProps("pane-1").keyboardFocusEnabled).toBe(false);
    expect(terminalProps("pane-2").keyboardFocusEnabled).toBe(false);
  });

  it("names, on a card's Try again and Leave it, the failure and the attempt the card showed — never one published since", () => {
    const onDismissOccupied = vi.fn();
    const offer = (run: number) => ({ registry: "live" as const, name: null, run });
    const failed = (op: number) => ({ run: 4, build: { op, index: 0 } });
    render({ failedPanes: { "pane-1": failed(5) }, occupiedPanes: { "pane-2": offer(4) }, onDismissOccupied });
    const { onRetryPlan } = paneProps("pane-1");
    const { onDismissOccupied: leave } = paneProps("pane-2");
    // The same attempt's plan failed again since, under another build.
    render({ failedPanes: { "pane-1": failed(8) }, occupiedPanes: { "pane-2": offer(7) }, onDismissOccupied });
    act(() => {
      onRetryPlan?.();
      leave?.();
    });
    expect(callbacks.onRetryPlanBuild).toHaveBeenCalledWith("pane-1", failed(5));
    expect(onDismissOccupied).toHaveBeenCalledWith("pane-2", 4);
    // Nothing held for either: neither click is offered.
    render();
    expect(paneProps("pane-1").onRetryPlan).toBeUndefined();
    expect(paneProps("pane-2").onDismissOccupied).toBeUndefined();
  });

  it("withdraws restart when the machine blocks it or has no decision yet", () => {
    render();
    expect(paneProps("pane-1").onRestart).toBeDefined();
    render({ paneActions: { "pane-1": { canWake: false, canStop: false, restart: null, suspendBlock: "busy" } } });
    expect(paneProps("pane-1").onRestart).toBeUndefined();
    expect(paneProps("pane-2").onRestart).toBeUndefined();
  });

  it("addresses a running restart to the run shown when the action was offered", () => {
    render();
    const restart = paneProps("pane-1").onRestartRunning;
    render({ paneActions: { "pane-1": {
      canWake: false, canStop: true, restart: { ...liveRestart, run: 4, canResume: false }, suspendBlock: null,
    } } });
    expect(paneProps("pane-1").onRestartRunning).toBeUndefined();
    restart?.();
    expect(callbacks.onRestartAgent).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-1", "resume", liveRestart);
  });

  it("omits a duplicate new session only when Wake would start one for the same target", () => {
    const restart = {
      ...liveRestart, canResume: false, conversation: null,
      slot: { kind: "exited", open: { op: 1, index: 0 }, session: 7 },
    };
    for (const canWake of [true, false]) {
      render({ paneActions: { "pane-1": { canWake, canStop: false, restart, suspendBlock: "stopped" } } });
      expect(paneProps("pane-1").canStart).toBe(canWake);
      expect(paneProps("pane-1").canStartFresh).toBe(!canWake);
    }
  });

  it("keeps an explicit new session addressed to the exit even without resume support", async () => {
    const exited = {
      ...liveRestart, canResume: false,
      slot: { kind: "exited", open: { op: 1, index: 0 }, session: 7 },
    };
    render({ paneActions: { "pane-1": { canWake: false, canStop: false, restart: exited, suspendBlock: "stopped" } } });
    const pane = paneProps("pane-1");
    expect(pane.canStart).toBe(false);
    expect(pane.canStartFresh).toBe(true);
    expect(pane.onRestartRunning).toBeUndefined();
    render();
    await pane.onRestart?.("fresh");
    expect(callbacks.onRestartAgent).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-1", "fresh", exited);
    expect(callbacks.onStartAgent).not.toHaveBeenCalled();
  });

  it("gives each terminal pane its working directory, which its path links open relative to", () => {
    render();

    expect(terminalProps("pane-1").cwd).toBe("/repo");
  });

  it("keeps an exit while minimized, resumes it when revealed, then remounts by epoch", async () => {
    render({ viewByWs: { "ws-1": { minimized: ["pane-1"] } } });
    const hidden = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(hidden.classList.contains("pane--hidden")).toBe(true);

    act(() => {
      sessions.exit("pane-1", 0);
      terminalProps("pane-1").onExit?.(0, false);
    });
    render({ viewByWs: { "ws-1": {} } });
    const revealed = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(revealed.classList.contains("pane--hidden")).toBe(false);
    expect(revealed.textContent).toContain("Agent exited");

    const restartButton = present(revealed.querySelector<HTMLButtonElement>(
      ".pane__exit-action--primary",
    ), "the .pane__exit-action--primary element");
    await act(async () => restartButton.click());
    expect(callbacks.onStartAgent).toHaveBeenCalledWith("ws-1", "pane-1");
    expect(callbacks.onRestartAgent).not.toHaveBeenCalled();

    // The restart ends the old session before remounting the pane by epoch.
    // With the process gone the registry has no exit left to report, so the
    // card cannot come back over the terminal the restart just started.
    act(() => sessions.reset());
    render({
      viewByWs: { "ws-1": {} },
      restartEpochs: { "pane-1": 1 },
    });
    expect(
      document.querySelector("[data-pane-id='pane-1'] .pane__exit"),
    ).toBeNull();
  });

  it("does not put an archived workspace on the stage at all — not even hidden", () => {
    const [first, second] = twoWorkspaces;
    render({
      workspaces: [first, { ...second, archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } }],
    });
    expect(document.querySelectorAll(".deck__workspace")).toHaveLength(1);
    expect(document.querySelector("[data-pane-id='pane-3']")).toBeNull();
    expect(document.querySelector("[data-pane-id='pane-1']")).not.toBeNull();
  });

  it("removes a tray popover when a programmatic workspace switch hides its source", () => {
    const viewByWs = { "ws-1": { minimized: ["pane-1"] } };
    render({ workspaces: twoWorkspaces, viewByWs });
    const trigger = present(document.querySelector<HTMLButtonElement>(
      ".deck__workspace:not(.deck__workspace--hidden) .minimized-overflow__trigger",
    ), "the .deck__workspace:not(.deck__workspace--hidden) .minimized-overflow__trigger element");
    act(() => trigger.click());
    expect(document.querySelector("[role='dialog']")).not.toBeNull();

    render({ workspaces: twoWorkspaces, viewByWs, activeId: "ws-2" });
    expect(document.querySelector("[role='dialog']")).toBeNull();
  });

  it("removes a tray tooltip when a programmatic workspace switch hides its source", () => {
    const viewByWs = { "ws-1": { minimized: ["pane-1"] } };
    render({ workspaces: twoWorkspaces, viewByWs });
    // happy-dom reports zero widths, so the chip lives in the +N popover.
    act(() =>
      present(document
        .querySelector<HTMLButtonElement>(
          ".deck__workspace:not(.deck__workspace--hidden) .minimized-overflow__trigger",
        ), "the .deck__workspace:not(.deck__workspace--hidden) .minimized-overflow__trigger element")
        .click(),
    );
    const item = present(document.querySelector<HTMLButtonElement>(
      "[role='dialog'] .minimized--chip",
    ), "the [role='dialog'] .minimized--chip element");
    act(() => item.focus());
    expect(document.querySelector("[role='tooltip']")).not.toBeNull();

    render({ workspaces: twoWorkspaces, viewByWs, activeId: "ws-2" });
    expect(document.querySelector("[role='tooltip']")).toBeNull();
  });
});

describe("DeckStage — the open team's slice", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  const paneEl = (paneId: string) =>
    present(document.querySelector<HTMLElement>(`[data-pane-id='${paneId}']`), "the element matching `[data-pane-id='${paneId}']`");

  /** pane-1 on team-1; pane-2 and pane-3 on team-2. */
  const twoTeams = [
    {
      ...workspaces[0],
      teams: [team("team-1", "/repo"), team("team-2", "/repo/wt")],
      panes: [
        { id: "pane-1", agentType: "codex", ...on("team-1", "lead") },
        { id: "pane-2", agentType: "codex", ...on("team-2", "lead") },
        { id: "pane-3", agentType: "codex", ...on("team-2", "impl-1") },
      ],
    },
  ];
  const specs = {
    "pane-1": { command: "codex", args: [], env: [] },
    "pane-2": { command: "codex", args: [], env: [] },
    "pane-3": { command: "codex", args: [], env: [] },
  };

  it("lays out the open team only: the other team's panes stay mounted, off the grid and off the shelf", () => {
    // pane-1 is minimized AND on the team that is not open. It must be
    // neither on the grid nor on the shelf — a shelf offering a pane of a
    // closed team back would restore it into a grid it is not part of —
    // while its terminal stays mounted through the level change.
    render({
      workspaces: twoTeams,
      specByPane: specs,
      viewByWs: { "ws-1": { teamOpen: "team-2", minimized: ["pane-1"] } },
    });
    expect(paneEl("pane-1").classList.contains("pane--hidden")).toBe(true);
    expect(paneEl("pane-2").classList.contains("pane--hidden")).toBe(false);
    expect(paneEl("pane-3").classList.contains("pane--hidden")).toBe(false);
    expect(document.querySelector(".deck__tray")).toBeNull();
    expect(terminalProps("pane-1").paneId).toBe("pane-1");
  });

  it("speaks of the open team when its grid is empty, whatever the other team is doing", () => {
    // pane-1, the closed team's, is on no hidden list — and still does not
    // count as "on the grid": the word is about team-2, all of it minimized.
    render({
      workspaces: twoTeams,
      specByPane: specs,
      viewByWs: { "ws-1": { teamOpen: "team-2", minimized: ["pane-2", "pane-3"] } },
    });
    expect(present(document.querySelector(".deck__grid-empty-title"), "the .deck__grid-empty-title element").textContent).toBe(
      "Every agent on this team is minimized",
    );
    expect(shelfRows()).toEqual(["Minimized:", "Codex 2", "Codex 3"]);
  });

  it("lays out nothing at the cards level, and says nothing about an empty grid", () => {
    render({
      workspaces: twoTeams,
      specByPane: specs,
      viewByWs: { "ws-1": { teamOpen: undefined } },
    });
    for (const paneId of ["pane-1", "pane-2", "pane-3"]) {
      expect(paneEl(paneId).classList.contains("pane--hidden")).toBe(true);
    }
    expect(document.querySelector(".deck__grid-empty")).toBeNull();
    expect(document.querySelector(".deck__tray")).toBeNull();
  });

  it("keeps a pane's node through the drill-down, the return, and a rename of its team", () => {
    // The mount contract: a terminal is never torn down for a change of
    // level. The node is the proof — a layer that unmounted the closed
    // teams' panes, or keyed its container on the team's name, hands back
    // a different element here.
    render({ workspaces: twoTeams, specByPane: specs, viewByWs: { "ws-1": { teamOpen: undefined } } });
    const node = paneEl("pane-2");
    expect(node.classList.contains("pane--hidden")).toBe(true);

    render({ workspaces: twoTeams, specByPane: specs, viewByWs: { "ws-1": { teamOpen: "team-2" } } });
    expect(paneEl("pane-2")).toBe(node);
    expect(node.classList.contains("pane--hidden")).toBe(false);

    const renamed = [
      {
        ...twoTeams[0],
        teams: [team("team-1", "/repo"), { ...team("team-2", "/repo/wt"), name: "platform" }],
      },
    ];
    render({ workspaces: renamed, specByPane: specs, viewByWs: { "ws-1": { teamOpen: "team-2" } } });
    expect(paneEl("pane-2")).toBe(node);

    render({ workspaces: renamed, specByPane: specs, viewByWs: { "ws-1": { teamOpen: undefined } } });
    expect(paneEl("pane-2")).toBe(node);
    expect(node.classList.contains("pane--hidden")).toBe(true);
  });
});

describe("DeckStage — the tiles stand where the frame puts them", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
    vi.mocked(AgentPane).mockClear();
    for (const callback of Object.values(callbacks)) callback.mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  const paneEl = (paneId: string) =>
    present(document.querySelector<HTMLElement>(`[data-pane-id='${paneId}']`), "the element matching `[data-pane-id='${paneId}']`");
  const grid = () => present(document.querySelector<HTMLElement>(".deck__grid"), "the .deck__grid element");

  /** pane-1, pane-2 and pane-3 on team-1. */
  const three = [
    {
      ...workspaces[0],
      panes: [
        { id: "pane-1", agentType: "codex", ...on("team-1", "lead") },
        { id: "pane-2", agentType: "codex", ...on("team-1", "impl-1") },
        { id: "pane-3", agentType: "codex", ...on("team-1", "impl-2") },
      ],
    },
  ];
  const specs = {
    "pane-1": { command: "codex", args: [], env: [] },
    "pane-2": { command: "codex", args: [], env: [] },
    "pane-3": { command: "codex", args: [], env: [] },
  };

  /** Two tiles side by side, as the arrangement lays them under a gap of 6
   * and a padding of 0/6/6/6: one boundary, at half the width less 3. Each
   * hole is its tile inside a border of 1 and under a header of 28, and the
   * tray stands under them as `tray` says. */
  const sideBySide = (left: string, right: string, tray: boolean): Frame => ({
    across: [
      { of: 0, px: 0 },
      { of: 1, px: 0 },
      { of: 0.5, px: -3 },
    ],
    down: [
      { of: 0, px: 0 },
      { of: 1, px: 0 },
    ],
    tiles: [
      {
        pane: left,
        left: { line: 0, px: 6 },
        right: { line: 2, px: 0 },
        top: { line: 0, px: 0 },
        bottom: { line: 1, px: -6 },
        hole: { widthOf: 0.5, widthPx: -11, heightOf: 1, heightPx: -36 },
      },
      {
        pane: right,
        left: { line: 2, px: 6 },
        right: { line: 1, px: -6 },
        top: { line: 0, px: 0 },
        bottom: { line: 1, px: -6 },
        hole: { widthOf: 0.5, widthPx: -11, heightOf: 1, heightPx: -36 },
      },
    ],
    dividers: [],
    corners: [],
    tray,
  });
  /** The stage over the frame `frame` gives each open team. */
  const framedBy = (frame: (ws: Workspace) => Frame) => (ws: Workspace, view: WorkspaceView | undefined) => {
    const ask = askOf(ws, view);
    return ask === null ? null : { ask, frame: frame(ws) };
  };

  /** A tile's side: a line of the frame, its px past it, and for a span
   * less another line and its px — nothing measured. */
  const SIDE = /^calc\(var\(--kd-[xy]\d+\) \+ -?[\d.e+-]+px( - var\(--kd-[xy]\d+\) - -?[\d.e+-]+px)?\)$/;
  /** A line: a share of the grid's box and a px, as the frame gives them. */
  const LINE = /^calc\(-?[\d.e+-]+ \* 100% \+ -?[\d.e+-]+px\)$/;

  it("stands each member the frame shows on its tile, and hides the rest, still mounted", () => {
    render({
      workspaces: three,
      specByPane: specs,
      viewByWs: { "ws-1": { minimized: ["pane-2"] } },
      frameOf: framedBy(() => sideBySide("pane-1", "pane-3", true)),
    });
    expect(grid().style.getPropertyValue("--kd-x2")).toBe("calc(0.5 * 100% + -3px)");
    expect(paneEl("pane-1").classList.contains("pane--hidden")).toBe(false);
    expect(paneProps("pane-1").place?.left).toBe("calc(var(--kd-x0) + 6px)");
    expect(paneEl("pane-3").classList.contains("pane--hidden")).toBe(false);
    expect(paneProps("pane-3").place).toMatchObject({
      left: "calc(var(--kd-x2) + 6px)",
      width: "calc(var(--kd-x1) + -6px - var(--kd-x2) - 6px)",
    });
    expect(paneEl("pane-2").classList.contains("pane--hidden")).toBe(true);
    expect(paneProps("pane-2").place).toBeNull();
    expect(terminalProps("pane-2").paneId).toBe("pane-2");
  });

  it("hands each member on a tile its tile's hole's form, the frame's own, down to its terminal, and one off the grid none", () => {
    const frame = sideBySide("pane-1", "pane-3", true);
    render({
      workspaces: three,
      specByPane: specs,
      viewByWs: { "ws-1": { minimized: ["pane-2"] } },
      frameOf: framedBy(() => frame),
    });
    for (const tile of frame.tiles) {
      expect(paneProps(tile.pane).form).toBe(tile.hole);
      expect(terminalProps(tile.pane).form).toBe(tile.hole);
    }
    expect(paneProps("pane-2").form).toBeNull();
    expect(terminalProps("pane-2").form).toBeNull();
  });

  it("stands the tray's shelf where the frame says it stands, and nowhere else", () => {
    // pane-2 minimized has its entry; whether a shelf stands under the
    // grid is the frame's word all the same — the row its holes gave up.
    const minimized = { "ws-1": { minimized: ["pane-2"] } };
    render({ workspaces: three, specByPane: specs, viewByWs: minimized, frameOf: framedBy(() => sideBySide("pane-1", "pane-3", false)) });
    expect(document.querySelector(".deck__tray")).toBeNull();
    render({ workspaces: three, specByPane: specs, viewByWs: minimized, frameOf: framedBy(() => sideBySide("pane-1", "pane-3", true)) });
    expect(shelfRows()).toEqual(["Minimized:", "Codex 2"]);
  });

  it("orders the shelf by the team's places as the arrangement's snapshot says them, not by the deck", () => {
    const viewByWs = { "ws-1": { minimized: ["pane-2", "pane-3"] } };
    const shaped = (places: string[]): Snapshot => ({
      seen: 1,
      read: true,
      teams: [
        {
          team: "team-1",
          custom: true,
          places,
          lead: null,
          offers: { even: { kind: "open" }, leadOthers: { kind: "open" }, undo: { kind: "refused", refusal: { kind: "nothingToUndo" } } },
          undo: null,
        },
      ],
    });
    render({ workspaces: three, specByPane: specs, viewByWs });
    expect(shelfRows()).toEqual(["Minimized:", "Codex 2", "Codex 3"]);
    render({ workspaces: three, specByPane: specs, viewByWs, arrangement: shaped(["pane-3", "pane-1", "pane-2"]) });
    expect(shelfRows()).toEqual(["Minimized:", "Codex 3", "Codex 2"]);
  });

  it("offers Keep on the stage on the header of a member on loan to the maximize, and of no other", () => {
    render({ workspaces: three, specByPane: specs, viewByWs: { "ws-1": { focus: ["pane-3"], minimized: ["pane-3"] } } });
    expect(paneProps("pane-3").keep).toBe(true);
    expect(paneProps("pane-1").keep).toBe(false);
    paneProps("pane-3").onKeep();
    expect(callbacks.onKeep).toHaveBeenCalledWith("ws-1", "pane-3");
  });

  it("offers no Keep on the stage to a member on loan standing alone — its maximize masked, a plain tile with no maximize to end", () => {
    render({ workspaces: three, specByPane: specs, viewByWs: { "ws-1": { focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] } } });
    expect(paneProps("pane-3").keep).toBe(false);
  });

  it("styles a tile only by the frame's lines, and the lines only by the box's share and px", () => {
    render({ workspaces: three, specByPane: specs, frameOf: framedBy(() => sideBySide("pane-1", "pane-2", false)) });
    const lines = grid().style;
    const names = Array.from({ length: lines.length }, (_, at) => lines.item(at));
    expect(names.sort()).toEqual(["--kd-x0", "--kd-x1", "--kd-x2", "--kd-y0", "--kd-y1"]);
    for (const name of names) expect(lines.getPropertyValue(name)).toMatch(LINE);
    for (const pane of ["pane-1", "pane-2"]) {
      const tile = present(paneProps(pane).place, `${pane}'s place`);
      expect(Object.keys(tile).sort()).toEqual(["height", "left", "top", "width"]);
      for (const side of Object.values(tile)) expect(side).toMatch(SIDE);
    }
  });

  it("offers minimize while more than one member is on the grid — a maximized one too — and not on the last", () => {
    render();
    expect(paneProps("pane-1").minimize).toBeNull();
    expect(paneEl("pane-1").querySelector(".pane__action--minimize")).not.toBeNull();
    act(() => present(paneEl("pane-2").querySelector<HTMLButtonElement>(".pane__action--minimize"), "pane-2's minimize").click());
    expect(callbacks.onMinimize).toHaveBeenCalledWith("ws-1", "pane-2");

    // One tile, two on the grid: still minimizable, and not solo — the
    // way back out of the spotlight stays on its header.
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    expect(paneProps("pane-1").minimize).toBeNull();
    expect(paneProps("pane-1").solo).toBe(false);
    expect(paneEl("pane-1").querySelector("[aria-label='Restore Codex 1']")).not.toBeNull();

    // The last on the grid: no control, the rule's refusal handed down for
    // its menu to say — and its menu's door still wired.
    render({ viewByWs: { "ws-1": { minimized: ["pane-2"] } } });
    expect(paneEl("pane-1").querySelector(".pane__action--minimize")).toBeNull();
    expect(paneProps("pane-1").minimize).toEqual({ kind: "lastVisible" });
    callbacks.onMinimize.mockClear();
    paneProps("pane-1").onMinimize();
    expect(callbacks.onMinimize).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-1");
  });

  it("marks on the titles where the keys go: the selected one's bold, the rest quiet — and none with one on the grid", () => {
    const title = (paneId: string) => present(paneEl(paneId).querySelector(".pane__title"), `${paneId}'s title`).className;
    render({ selectedPaneId: "pane-1" });
    // The person is in the window; two are on the grid, as the rule counts.
    expect(paneProps("pane-1").windowFocused).toBe(true);
    expect(paneProps("pane-1").alone).toBe(false);
    expect(title("pane-1")).toBe("pane__title pane__title--here");
    expect(title("pane-2")).toBe("pane__title pane__title--dim");

    render({ selectedPaneId: "pane-1", viewByWs: { "ws-1": { minimized: ["pane-2"] } } });
    expect(paneProps("pane-1").alone).toBe(true);
    expect(title("pane-1")).toBe("pane__title");
  });

  it("greys its header menu's Minimize on the last on the grid, saying why — the same rule the control shows by", () => {
    render({ viewByWs: { "ws-1": { minimized: ["pane-2"] } } });
    act(() =>
      present(paneEl("pane-1").querySelector(".pane__bar"), "pane-1's bar").dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true }),
      ),
    );
    const minimize = present(
      [...document.querySelectorAll<HTMLElement>("[role='menuitem']")].find((item) => item.textContent?.startsWith("Minimize")),
      "the menu's Minimize",
    );
    expect(minimize.getAttribute("aria-disabled")).toBe("true");
    expect(minimize.textContent).toBe("MinimizeCan't minimize the last agent on the stage.");
    act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
  });

  it("hides every tile of a workspace whose frame is not in — an empty grid, never a hole", () => {
    render({ frameOf: () => null });
    for (const pane of ["pane-1", "pane-2"]) expect(paneEl(pane).classList.contains("pane--hidden")).toBe(true);
    expect(grid().getAttribute("style")).toBeNull();
  });

  it("renders nothing when the window resizes: the grid's box is CSS's", () => {
    const commits: string[] = [];
    const profiled = () =>
      createElement(Profiler, { id: "stage", onRender: (_id, phase) => commits.push(phase) }, stageElement(props(), statusTracker));
    act(() => root.render(profiled()));
    expect(commits).not.toHaveLength(0);
    const before = commits.length;
    act(() => {
      window.dispatchEvent(new Event("resize"));
    });
    expect(commits).toHaveLength(before);
  });
});

describe("DeckStage — a divider's handles on the open team's stage", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(Divider).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
    // The press let go, whatever a case left of it.
    window.dispatchEvent(pointerEvent("pointerup"));
    vi.unstubAllGlobals();
  });

  /** The divider between each two neighbours a frame shows, side by side,
   * on its third line across. */
  const between = (before: string, after: string): DividerAt => ({
    between: { before, after },
    axis: "across",
    line: 2,
    from: { line: 0, px: 0 },
    to: { line: 1, px: -6 },
  });
  /** The frame of `ask` as the arrangement lays its gaps: a divider between
   * each two members it shows — none for a frame of one tile, a maximize
   * among them. */
  const divided = (ask: FrameAsk): Frame => {
    const frame = shownFrame(ask);
    const panes = frame.tiles.map((tile) => tile.pane);
    return {
      ...frame,
      across: [...frame.across, { of: 0.5, px: -3 }],
      dividers: panes.slice(1).map((after, at) => between(panes[at], after)),
    };
  };
  const frameOf = (ws: Workspace, view: WorkspaceView | undefined) => {
    const ask = askOf(ws, view);
    return ask === null ? null : { ask, frame: divided(ask) };
  };

  const render = (overrides: DeckStageOverrides = {}, gesture?: Parameters<typeof stageElement>[2]) =>
    act(() => root.render(stageElement(props({ workspaces: twoWorkspaces, frameOf, ...overrides }), statusTracker, gesture)));

  const handles = (wsId: string) => [...document.querySelectorAll<HTMLElement>(`main:nth-of-type(${wsId === "ws-1" ? 1 : 2}) .deck__grid > .deck__divider`)];
  /** The props of each handle the last render drew. */
  const drawn = () => vi.mocked(Divider).mock.calls.slice(-handles("ws-1").length).map(([handle]) => handle);

  it("draws a handle in each gap of the open team's frame, where the frame puts it, with the handle's hint", () => {
    render();
    expect(handles("ws-1")).toHaveLength(1);
    expect(handles("ws-1")[0].getAttribute("role")).toBe("separator");
    expect(drawn()).toEqual([
      expect.objectContaining({ style: dividerStyle(between("pane-1", "pane-2")), axis: "across", hint: DIVIDER_WORDS.hint }),
    ]);
  });

  it("draws none on a workspace behind the one in front", () => {
    render();
    expect(handles("ws-2")).toEqual([]);
    render({ activeId: "ws-2" });
    expect(handles("ws-1")).toEqual([]);
    expect(handles("ws-2")).toHaveLength(1);
  });

  it("draws none under a maximize: its frame is one tile", () => {
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    expect(handles("ws-1")).toEqual([]);
  });

  it("draws none at the cards level: there is no frame", () => {
    render({ viewByWs: { "ws-1": { teamOpen: undefined } } });
    expect(document.querySelector(".team-card")).not.toBeNull();
    expect(handles("ws-1")).toEqual([]);
  });

  it("drags a handle on the stage in front: the gesture's line on its grid, its labels over its tiles, each member by its header's name", async () => {
    const frames: FrameRequestCallback[] = [];
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => frames.push(run));
    vi.stubGlobal("cancelAnimationFrame", () => {});
    const measure = createStageMeasure();
    measure.set({ area: { width: 1440, height: 860 }, n: 1 });
    const gesture = createStageGesture({
      track: trackDoor().door,
      frame: frameDoor().door,
      zones: zonesDoor().door,
      stage: { shape: () => Promise.resolve({ kind: "unanswered" }) },
      measure,
    });
    render({}, gesture);
    const [handle] = handles("ws-1");
    act(() => void handle.dispatchEvent(pointerEvent("pointerdown", { clientX: 700, clientY: 300, buttons: 1 })));
    // Toward pane-1, past its least size (trackAt): 50 px on, a release
    // there minimizing it.
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 620, clientY: 300, buttons: 1 })));
    await act(async () => new Promise<void>((resolve) => setTimeout(resolve, 0)));
    act(() => {
      for (const run of frames.splice(0)) run(0);
    });
    const grid = present(document.querySelector<HTMLElement>("main:nth-of-type(1) .deck__grid"), "ws-1's grid");
    expect(grid.style.getPropertyValue("--kd-x2")).toBe("calc(0.5 * 100% + -53px)");
    const labels = [...grid.querySelectorAll<HTMLElement>(":scope > .deck__gesture .deck__gesture-label")];
    // pane-1 by its header's name: the first Codex.
    expect(labels.map((label) => [label.textContent, label.hasAttribute("data-dim")])).toEqual([
      ["Release to minimize Codex 1", true],
      ["", false],
    ]);
    expect(document.querySelector("main:nth-of-type(2) .deck__gesture")).toBeNull();
    gesture.dispose();
  });

  it("holds on its grid the lines its press's picture rides by a share of the gesture's way, over the frame's own, while the picture is pinned there", async () => {
    const measure = createStageMeasure();
    measure.set({ area: { width: 1440, height: 860 }, n: 1 });
    // pane-2's far edge goes half the boundary's way, as an edge inside a
    // part that moves does.
    const doors = trackDoor();
    const gesture = createStageGesture({
      track: async (ask) => {
        const answer = await doors.door(ask);
        return answer.kind === "answered" ? { ...answer, track: { ...answer.track, inner: [{ pane: "pane-2", edge: "right", share: 0.5 }] } } : answer;
      },
      frame: frameDoor().door,
      zones: zonesDoor().door,
      stage: { shape: () => Promise.resolve({ kind: "unanswered" }) },
      measure,
    });
    render({}, gesture);
    const grid = present(document.querySelector<HTMLElement>("main:nth-of-type(1) .deck__grid"), "ws-1's grid");
    const own = grid.style.getPropertyValue("--kd-x0");
    // Pressed and moved past the start of a drag: the gesture starts.
    vi.stubGlobal("requestAnimationFrame", () => 1);
    vi.stubGlobal("cancelAnimationFrame", () => {});
    act(() => void handles("ws-1")[0].dispatchEvent(pointerEvent("pointerdown", { clientX: 700, clientY: 300, buttons: 1 })));
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 680, clientY: 300, buttons: 1 })));
    await act(async () => new Promise<void>((resolve) => setTimeout(resolve, 0)));
    const { rides } = present(gesture.getSnapshot(), "the press's picture");
    expect(rides).toHaveLength(1);
    for (const ride of rides) expect(grid.style.getPropertyValue(ride.name)).toBe(ride.value);
    expect(grid.style.getPropertyValue("--kd-x0")).toBe(own);
    gesture.dispose();
  });
});

describe("DeckStage — a corner's handles on the open team's stage", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(Corner).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
    // The press let go, whatever a case left of it.
    window.dispatchEvent(pointerEvent("pointerup"));
    vi.unstubAllGlobals();
  });

  /** ws-1 with a third member on its team, and ws-2 behind it. */
  const threeAndTwo = [
    { ...workspaces[0], panes: [...workspaces[0].panes, { id: "pane-5", agentType: "codex", ...on("team-1", "impl-2") }] },
    twoWorkspaces[1],
  ];
  /** The frame of `ask` as the arrangement lays a team of three: the first
   * member beside the stack of the other two, their boundary ending on the
   * stack's — a T — each divider on a line of its own. A frame of fewer
   * tiles — two side by side, a maximize — lays no corner. */
  const cornered = (ask: FrameAsk): Frame => {
    const frame = shownFrame(ask);
    const [first, second, third] = frame.tiles.map((tile) => tile.pane);
    if (third === undefined) return frame;
    const across: DividerAt = { between: { before: first, after: second }, axis: "across", line: 2, from: { line: 0, px: 0 }, to: { line: 1, px: 0 } };
    const down: DividerAt = { between: { before: second, after: third }, axis: "down", line: 2, from: { line: 2, px: 6 }, to: { line: 1, px: 0 } };
    return {
      ...frame,
      across: [...frame.across, { of: 0.5, px: -3 }],
      down: [...frame.down, { of: 0.5, px: -3 }],
      dividers: [across, down],
      corners: [{ across: [across.between], down: [down.between] }],
    };
  };
  const frameOf = (ws: Workspace, view: WorkspaceView | undefined) => {
    const ask = askOf(ws, view);
    return ask === null ? null : { ask, frame: cornered(ask) };
  };

  const render = (overrides: DeckStageOverrides = {}, gesture?: Parameters<typeof stageElement>[2]) =>
    act(() => root.render(stageElement(props({ workspaces: threeAndTwo, frameOf, ...overrides }), statusTracker, gesture)));

  /** `wsId`'s grid's handles, the dividers' and the corners', in the
   * document's order. */
  const handlesOf = (wsId: string) => [
    ...document.querySelectorAll<HTMLElement>(`main:nth-of-type(${wsId === "ws-1" ? 1 : 2}) .deck__grid > :is(.deck__divider, .deck__corner)`),
  ];
  const corners = (wsId: string) => handlesOf(wsId).filter((handle) => handle.classList.contains("deck__corner"));

  it("draws a handle at each corner of the open team's frame, after the dividers' handles, where the frame puts it, with the corner's hint", () => {
    render();
    expect(handlesOf("ws-1").map((handle) => handle.classList.contains("deck__corner"))).toEqual([false, false, true]);
    const [place] = cornerPlaces(present(frameOf(threeAndTwo[0], OPEN["ws-1"]), "ws-1's frame").frame);
    expect(vi.mocked(Corner).mock.calls.slice(-corners("ws-1").length).map(([handle]) => handle)).toEqual([
      expect.objectContaining({ style: place.style, hint: CORNER_WORDS.hint }),
    ]);
  });

  it("draws none on a workspace behind the one in front", () => {
    render();
    expect(corners("ws-2")).toEqual([]);
    render({ activeId: "ws-2" });
    expect(corners("ws-1")).toEqual([]);
  });

  it("draws none under a maximize: its frame is one tile", () => {
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    expect(corners("ws-1")).toEqual([]);
  });

  it("draws none at the cards level: there is no frame", () => {
    render({ viewByWs: { "ws-1": { teamOpen: undefined } } });
    expect(document.querySelector(".team-card")).not.toBeNull();
    expect(corners("ws-1")).toEqual([]);
  });

  /** The corner's gesture as the runtime makes it, over the test's track
   * and frame doors at the stage's measure, its shapes asked of `shapes`. */
  const cornerGesture = () => {
    vi.stubGlobal("requestAnimationFrame", () => 1);
    vi.stubGlobal("cancelAnimationFrame", () => {});
    const measure = createStageMeasure();
    measure.set({ area: { width: 1440, height: 860 }, n: 1 });
    const doors = trackDoor();
    const shapes: ShapeAsk[] = [];
    const gesture = createStageGesture({
      track: doors.door,
      frame: frameDoor().door,
      zones: zonesDoor().door,
      stage: {
        shape: (_ws, _team, ask) => {
          shapes.push(ask);
          return Promise.resolve({ kind: "unanswered" });
        },
      },
      measure,
    });
    return { gesture, doors, shapes };
  };

  it("starts the corner's gesture on a press of its handle, and asks both its splits equal on a double-click", async () => {
    const { gesture, doors, shapes } = cornerGesture();
    render({}, gesture);
    const [handle] = corners("ws-1");
    const ask = present(askOf(threeAndTwo[0], OPEN["ws-1"]), "ws-1's open team");
    const corner = { frame: ask, area: { width: 1440, height: 860 }, across: { before: "pane-1", after: "pane-2" }, down: { before: "pane-2", after: "pane-5" }, alone: false };

    act(() => void handle.dispatchEvent(pointerEvent("pointerdown", { clientX: 700, clientY: 300, buttons: 1 })));
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 710, clientY: 320, buttons: 1 })));
    expect(gesture.held()).toBe(true);
    expect(doors.asked).toEqual([{ kind: "corner", ...corner }]);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    expect(gesture.held()).toBe(false);
    // The press let go: the release the gesture called off swallows, and
    // the click after it, are spent before the case ends.
    act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: 710, clientY: 320 })));

    act(() => void handle.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    await act(async () => new Promise<void>((resolve) => setTimeout(resolve, 0)));
    expect(shapes).toEqual([{ intent: { kind: "equalizeCorner", corner }, asker: "divider" }]);
    gesture.dispose();
  });

  it("hands each handle's press and double-click the corner it stands for", async () => {
    // A second T, far down the first's boundary across: its own divider
    // down, between pane-5 and pane-2, on a line of its own.
    const twoCornered = (ask: FrameAsk): Frame => {
      const frame = cornered(ask);
      const [across] = frame.dividers;
      if (across === undefined) return frame;
      const lower: DividerAt = { between: { before: "pane-5", after: "pane-2" }, axis: "down", line: frame.down.length, from: { line: 2, px: 6 }, to: { line: 1, px: 0 } };
      return {
        ...frame,
        down: [...frame.down, { of: 0.75, px: 0 }],
        dividers: [...frame.dividers, lower],
        corners: [...frame.corners, { across: [across.between], down: [lower.between] }],
      };
    };
    const { gesture, doors, shapes } = cornerGesture();
    const twoCorneredOf = (ws: Workspace, view: WorkspaceView | undefined) => {
      const asked = askOf(ws, view);
      return asked === null ? null : { ask: asked, frame: twoCornered(asked) };
    };
    render({ frameOf: twoCorneredOf }, gesture);
    const [, second] = corners("ws-1");
    const ask = present(askOf(threeAndTwo[0], OPEN["ws-1"]), "ws-1's open team");
    const corner = { frame: ask, area: { width: 1440, height: 860 }, across: { before: "pane-1", after: "pane-2" }, down: { before: "pane-5", after: "pane-2" }, alone: false };

    act(() => void second.dispatchEvent(pointerEvent("pointerdown", { buttons: 1 })));
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 10, clientY: 20, buttons: 1 })));
    expect(doors.asked).toEqual([{ kind: "corner", ...corner }]);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: 10, clientY: 20 })));

    act(() => void second.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    await act(async () => new Promise<void>((resolve) => setTimeout(resolve, 0)));
    expect(shapes).toEqual([{ intent: { kind: "equalizeCorner", corner }, asker: "divider" }]);
    gesture.dispose();
  });
});

describe("DeckStage — a tile moved by its header on the open team's stage", () => {
  let root: Root;
  let gesture: StageGesture;
  let zones: ReturnType<typeof zonesDoor>;
  let shapes: [string, string, ShapeAsk][];
  /** The frames asked for, run as the next paint runs them. */
  let frames: FrameRequestCallback[];

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    callbacks.onSelectPane.mockClear();
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => frames.push(run));
    vi.stubGlobal("cancelAnimationFrame", () => {});
    const measure = createStageMeasure();
    measure.set({ area: { width: 1440, height: 860 }, n: 1 });
    zones = zonesDoor();
    shapes = [];
    gesture = createStageGesture({
      track: trackDoor().door,
      frame: frameDoor().door,
      zones: zones.door,
      stage: {
        shape: (workspaceId, teamId, ask) => {
          shapes.push([workspaceId, teamId, ask]);
          return Promise.resolve({ kind: "unanswered" });
        },
      },
      measure,
    });
  });

  afterEach(() => {
    act(() => root.unmount());
    // The press let go, whatever a case left of it.
    window.dispatchEvent(pointerEvent("pointerup"));
    gesture.dispose();
    vi.unstubAllGlobals();
  });

  const render = (overrides: DeckStageOverrides = {}) =>
    act(() => root.render(stageElement(props({ workspaces: twoWorkspaces, ...overrides }), statusTracker, gesture)));
  const title = (pane: string) => present(document.querySelector<HTMLElement>(`[data-pane-id='${pane}'] .pane__title`), `${pane}'s title`);
  /** `pane`'s header pressed, and the pointer moved past the start of a
   * drag to `to`, the zones in. */
  const grabbed = async (pane: string, to: { clientX: number; clientY: number }) => {
    act(() => void title(pane).dispatchEvent(pointerEvent("pointerdown", { clientX: 600, clientY: 300, buttons: 1 })));
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { ...to, buttons: 1 })));
    await act(async () => new Promise<void>((resolve) => setTimeout(resolve, 0)));
    act(() => {
      for (const run of frames.splice(0)) run(0);
    });
  };

  it("grabs a tile of the stage in front by its header: its zones asked, its preview over its grid alone, the chip naming it, nothing selected", async () => {
    render();
    // On pane-1's strip on its right (ZONES), the grid's box at the
    // viewport's corner: a release there lays three tiles anew.
    await grabbed("pane-2", { clientX: 480, clientY: 300 });
    const ask = askOf(twoWorkspaces[0], openView()["ws-1"]);
    expect(zones.asked).toEqual([{ frame: ask, area: { width: 1440, height: 860 }, source: "pane-2" }]);
    expect(document.querySelector("main:nth-of-type(1) .deck__gridwrap > .deck__drop")).not.toBeNull();
    expect(document.querySelector("main:nth-of-type(2) .deck__drop")).toBeNull();
    expect([...document.querySelectorAll(".deck__drop-tile--lands")].map((outline) => outline.textContent)).toEqual(["Codex 1 29×35", "Codex 2 61×35", "pane-3 29×35"]);
    expect(document.querySelector(".deck__move-chip")?.textContent).toBe("Codex 2");
    expect(callbacks.onSelectPane).not.toHaveBeenCalled();

    act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: 480, clientY: 300 })));
    await act(async () => new Promise<void>((resolve) => setTimeout(resolve, 0)));
    expect(shapes).toEqual([["ws-1", "team-1", expect.objectContaining({ intent: { kind: "move", zones: { frame: ask, area: { width: 1440, height: 860 }, source: "pane-2" }, target: "pane-1", how: "right" }, asker: "divider" })]]);
    expect(document.querySelector(".deck__move-chip")).toBeNull();
    expect(document.querySelector(".deck__drop")).toBeNull();
    expect(callbacks.onSelectPane).not.toHaveBeenCalled();
  });

  it("selects a tile by a click on its header, let go where it was pressed", () => {
    render();
    act(() => void title("pane-2").dispatchEvent(pointerEvent("pointerdown", { clientX: 600, clientY: 300, buttons: 1 })));
    act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: 602, clientY: 300 })));
    act(() => void title("pane-2").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })));
    expect(zones.asked).toEqual([]);
    expect(callbacks.onSelectPane).toHaveBeenCalledWith("ws-1", "pane-2");
  });

  it("grabs nothing under a maximize: its frame is one tile", async () => {
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    await grabbed("pane-1", { clientX: 480, clientY: 300 });
    expect(zones.asked).toEqual([]);
    expect(gesture.held()).toBe(false);
    expect(document.querySelector(".deck__move-chip")).toBeNull();
  });
});

describe("DeckStage — the teams level", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
    for (const callback of Object.values(callbacks)) callback.mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  const card = (teamId: string) =>
    present(document.querySelector<HTMLElement>(`[data-team-id='${teamId}']`), "the element matching `[data-team-id='${teamId}']`");
  const menuItems = () =>
    [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")].map(
      (item) => item.textContent,
    );

  /** api on its worktree (two agents), and docs whose worktree create failed. */
  const cards = [
    {
      ...workspaces[0],
      teams: [
        { id: "team-1", name: "api", location: { kind: "attached" as const, cwd: "/repo/.wt/api", branch: "kd/api" } },
        {
          id: "team-2",
          name: "docs",
          location: {
            kind: "provisioning" as const,
            intent: { repo: "/repo", path: "/repo/.wt/docs", branch: "kd/docs", index: 2 },
            error: "branch exists",
          },
        },
      ],
      panes: [
        { id: "pane-1", agentType: "codex", ...on("team-1", "lead") },
        { id: "pane-2", agentType: "codex", ...on("team-1", "impl-1") },
      ],
    },
  ];

  it("draws one card per team with its six things, and the whole card is the way in", () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } } });
    const api = card("team-1");
    expect(present(api.querySelector(".team-card__name"), "the .team-card__name element").textContent).toBe("api");
    expect(present(api.querySelector(".team-card__dot"), "the .team-card__dot element").classList.contains("team-dot--idle")).toBe(true);
    expect(present(api.querySelector(".team-card__branch"), "the .team-card__branch element").textContent).toContain("kd/api");
    expect(present(api.querySelector(".team-card__count"), "the .team-card__count element").textContent).toBe("2 agents");
    expect(present(api.querySelector(".team-card__dir"), "the .team-card__dir element").textContent).toBe("api");
    expect(present(api.querySelector<HTMLElement>(".team-card__dir"), "the .team-card__dir element").title).toBe("/repo/.wt/api");
    expect(api.classList.contains("team-card--pending")).toBe(false);
    // Nothing on the card but the menu is a control.
    expect(api.querySelectorAll("button")).toHaveLength(2);

    const docs = card("team-2");
    expect(docs.classList.contains("team-card--pending")).toBe(true);
    expect(present(docs.querySelector(".team-card__dot"), "the .team-card__dot element").classList.contains("team-dot--failed")).toBe(true);
    expect(present(docs.querySelector(".team-card__count"), "the .team-card__count element").textContent).toBe("No agents");
    expect(docs.textContent).not.toContain("branch exists");

    act(() => api.click());
    expect(callbacks.onEnterTeam).toHaveBeenCalledWith("ws-1", "team-1");
    act(() => present(docs.querySelector<HTMLButtonElement>(".team-card__open"), "the .team-card__open element").click());
    expect(callbacks.onEnterTeam).toHaveBeenLastCalledWith("ws-1", "team-2");
  });

  it("offers one menu on every card, with Retry only where the create failed, and performs each pick", () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } } });
    const menuOf = (label: string) =>
      act(() => present(card(label).querySelector<HTMLButtonElement>(`button[aria-label='Team ${label === "team-1" ? "api" : "docs"} actions']`), "the element matching `button[aria-label='Team ${label === \"team-1\" ? \"api\" : \"docs\"} actions']`").click());
    menuOf("team-1");
    // No "Open" line: the whole card is the way in. Opening the menu is not
    // entering the team either.
    // Every line is there; one that cannot act says why under it.
    // The team's shape follows its acts; not heard yet, its lines wait.
    expect(menuItems()).toEqual([
      "Add member",
      "Rename",
      "Resume teamNo agent on this team is stopped.",
      "Suspend team",
      "Disband",
      `Even grid${SHAPE_WORDS.notReady}`,
      `Focus${SHAPE_WORDS.notReady}`,
      `Undo${SHAPE_WORDS.notReady}`,
    ]);
    expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
    act(() => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")][4].click());
    expect(callbacks.onDisbandTeam).toHaveBeenCalledWith("ws-1", "team-1");

    menuOf("team-2");
    expect(menuItems()).toEqual([
      "Add member",
      "Rename",
      "Resume teamThis team has no agents.",
      "Suspend teamThis team has no agents.",
      "Disband",
      "Retry the worktree",
      `Even grid${SHAPE_WORDS.notReady}`,
      `Focus${SHAPE_WORDS.notReady}`,
      `Undo${SHAPE_WORDS.notReady}`,
    ]);
    act(() => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")][5].click());
    expect(callbacks.onRetryProvision).toHaveBeenCalledWith("ws-1", "team-2");

    menuOf("team-2");
    act(() => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")][0].click());
    expect(callbacks.onAddTeamMember).toHaveBeenCalledWith("ws-1", "team-2");
    expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
  });

  it("asks a team's arrangement for the shape a line of its card's ⋯ names, as the snapshot offers it — without opening the team itself", () => {
    const arrangement: Snapshot = {
      seen: 1,
      read: true,
      teams: [
        {
          team: "team-1",
          custom: false,
          places: ["pane-1", "pane-2"],
          lead: "pane-1",
          offers: { even: { kind: "refused", refusal: { kind: "alreadyEven" } }, leadOthers: { kind: "open" }, undo: { kind: "refused", refusal: { kind: "nothingToUndo" } } },
          undo: null,
        },
      ],
    };
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } }, arrangement });
    const open = () => act(() => present(card("team-1").querySelector<HTMLButtonElement>("button[aria-label='Team api actions']"), "the api menu").click());
    open();
    const items = () => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")];
    // The layout's own words, no pane's or role's; a rule before the
    // shape's lines.
    expect(menuItems().slice(-3)).toEqual(["Even gridAlready an even grid", "Focus", "UndoNothing to undo"]);
    expect(document.querySelectorAll("[role='separator']")).toHaveLength(1);
    act(() => items()[items().length - 3].click());
    expect(callbacks.onShapeTeam).not.toHaveBeenCalled();
    act(() => items()[items().length - 2].click());
    expect(callbacks.onShapeTeam).toHaveBeenCalledWith("ws-1", "team-1", { intent: { kind: "leadOthers" }, asker: "card" });
    // The outcome opens the team, not the card's own click.
    expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
  });

  it("asks a team's stopped agents back, and its running ones to stop, by the team", () => {
    const parked = [{ ...cards[0], panes: [cards[0].panes[0], { ...cards[0].panes[1], idle: { reason: "parked" as const } }] }];
    render({ workspaces: parked, viewByWs: { "ws-1": { teamOpen: undefined } } });
    const pick = (label: string) => {
      act(() => present(card("team-1").querySelector<HTMLButtonElement>("button[aria-label='Team api actions']"), "the api menu").click());
      const line = [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")].find((item) => item.textContent === label);
      act(() => present(line, `the ${label} line`).click());
    };

    pick("Resume 1 stopped agent");
    expect(callbacks.onResumeTeam).toHaveBeenCalledWith("ws-1", "team-1");
    pick("Suspend team");
    expect(callbacks.onSuspendTeam).toHaveBeenCalledWith("ws-1", "team-1");
    expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
  });

  it("tells the workspace's stage of a rename started on a card, from its menu and from its name", async () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } } });
    act(() => present(card("team-1").querySelector<HTMLButtonElement>("button[aria-label='Team api actions']"), "the api menu").click());
    act(() => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")][1].click());
    expect(callbacks.onRenameTeamStart).toHaveBeenCalledWith("ws-1");
    const field = present(card("team-1").querySelector<HTMLInputElement>(".team-card__rename"), "the rename field");
    act(() => field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));

    // A double click on the name, as the browser delivers it: two clicks,
    // then the double click that starts the rename — and the team is not
    // opened over it, though its window passes.
    vi.useFakeTimers();
    try {
      const name = present(card("team-1").querySelector<HTMLButtonElement>(".team-card__open"), "the team's name");
      for (const detail of [1, 2]) act(() => void name.dispatchEvent(new MouseEvent("click", { bubbles: true, detail })));
      act(() => void name.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, detail: 2 })));
      await act(() => vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS));
      expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
      expect(callbacks.onRenameTeamStart.mock.calls).toEqual([["ws-1"], ["ws-1"]]);
      const renaming = present(card("team-1").querySelector<HTMLInputElement>(".team-card__rename"), "the rename field");
      expect(document.activeElement).toBe(renaming);
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens a team by its name on a click that stood alone, once no second click came", async () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } } });
    vi.useFakeTimers();
    try {
      const name = present(card("team-1").querySelector<HTMLButtonElement>(".team-card__open"), "the team's name");
      act(() => void name.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })));
      await act(() => vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS - 1));
      expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(callbacks.onEnterTeam.mock.calls).toEqual([["ws-1", "team-1"]]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens nothing for a click on the name still waiting once a rename begins, or once the layer may no longer hold the keyboard", async () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } } });
    vi.useFakeTimers();
    try {
      const name = () => present(card("team-1").querySelector<HTMLButtonElement>(".team-card__open"), "the team's name");
      // A rename begun from the card's menu inside the window.
      act(() => void name().dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })));
      act(() => present(card("team-1").querySelector<HTMLButtonElement>("button[aria-label='Team api actions']"), "the api menu").click());
      act(() => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")][1].click());
      await act(() => vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS));
      expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
      const field = present(card("team-1").querySelector<HTMLInputElement>(".team-card__rename"), "the rename field");
      act(() => field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));

      // A dialog over the stage — or its workspace off screen — inside the
      // window.
      act(() => void name().dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })));
      render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } }, keyboardFocusEnabled: false });
      await act(() => vi.advanceTimersByTimeAsync(DOUBLE_CLICK_WINDOW_MS));
      expect(callbacks.onEnterTeam).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("renames inline from the menu: Enter commits the trimmed draft to the team by id", () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: undefined } } });
    act(() => present(card("team-1").querySelector<HTMLButtonElement>("button[aria-label='Team api actions']"), "the button[aria-label='Team api actions'] element").click());
    act(() => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")][1].click());
    const input = present(card("team-1").querySelector<HTMLInputElement>(".team-card__rename"), "the .team-card__rename element");
    expect(input.value).toBe("api");
    act(() => {
      // Through the prototype's setter: React's value tracker ignores a
      // value written on the instance, and would see no change to report.
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value setter").set, "the value setter").call(
        input,
        " platform ",
      );
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    expect(callbacks.onRenameTeam).toHaveBeenCalledWith("ws-1", "team-1", "platform");
  });

  it("shows a workspace with an empty team as its card, not as the sessions screen", () => {
    render({
      workspaces: [{ ...workspaces[0], panes: [] }],
      specByPane: {},
      viewByWs: { "ws-1": { teamOpen: undefined } },
    });
    expect(present(card("team-1").querySelector(".team-card__count"), "the .team-card__count element").textContent).toBe("No agents");
    expect(document.querySelector(".deck__setup")).toBeNull();
  });

  it("says there is no team in a workspace with none — no sessions list there", () => {
    teamSessions.props = null;
    render({ workspaces: [{ ...workspaces[0], teams: [], panes: [] }], specByPane: {} });
    expect(present(document.querySelector(".deck__grid-empty-title"), "the .deck__grid-empty-title element").textContent).toBe(NO_TEAMS_WORD.title);
    expect(teamSessions.props).toBeNull();
  });

  it("hides a background workspace with no team the way it hides every background workspace", () => {
    render({
      workspaces: [workspaces[0], { ...workspaces[0], id: "ws-2", teams: [], panes: [] }],
      specByPane: {},
      activeId: "ws-1",
    });
    const setup = present(document.querySelector<HTMLElement>(".deck__setup"), "the no-team layer");
    expect(setup.classList.contains("deck__workspace--hidden")).toBe(true);
    expect(setup.style.visibility).toBe("");
  });

  it("lists an open empty team's sessions in its directory, and continues them onto THAT team", () => {
    teamSessions.props = null;
    render({ workspaces: [{ ...workspaces[0], panes: [] }], specByPane: {} });
    expect(teamSessions.props).toMatchObject({ cwd: "/repo" });
    expect(document.querySelector(".deck__grid-empty")).toBeNull();
    const props: unknown = teamSessions.props;
    if (!isTeamSessionsFakeProps(props)) {
      throw new Error("expected the team sessions props");
    }
    const record: SessionHandle = { agent: "codex", sessionId: "s-1", cwd: "/repo" };
    props.onContinue("fork", record, "lead");
    expect(callbacks.onContinueSession).toHaveBeenCalledWith("ws-1", "team-1", "fork", record, "lead");
  });

  it("starts a fresh list — no role carried over — when another empty team is opened", () => {
    const two = [{ ...workspaces[0], teams: [team("team-1", "/repo"), team("team-2", "/repo/b")], panes: [] }];
    teamSessions.mounts = 0;
    render({ workspaces: two, specByPane: {} });
    render({ workspaces: two, specByPane: {}, viewByWs: { "ws-1": { teamOpen: "team-2" } } });
    expect(teamSessions.props).toMatchObject({ cwd: "/repo/b" });
    expect(teamSessions.mounts).toBe(2);
  });

  it("keeps the word, not the list, for an open team whose directory is being made", () => {
    teamSessions.props = null;
    render({
      workspaces: [
        {
          ...workspaces[0],
          teams: [{ id: "team-1", name: "team-1", location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/a", index: 1 } } }],
          panes: [],
        },
      ],
      specByPane: {},
    });
    expect(teamSessions.props).toBeNull();
    expect(present(document.querySelector(".deck__grid-empty-title"), "the .deck__grid-empty-title element").textContent).toBe("No agents on this team");
  });

  it("asks the folder-gone card for the role the catalog offers when the pane's cannot come along to the root's team", () => {
    // The catalog says the root's lead is taken, and the team is open to
    // an implementer past the one it holds.
    carried.byPane = new Map([["pane-3", { kind: "refused", refusal: { why: "taken", address: "lead", open: [{ role: "impl", address: "impl-2" }] } }]]);
    const lost = {
      ...workspaces[0],
      teams: [...workspaces[0].teams, team("team-lost", "/repo/gone")],
      panes: [
        ...workspaces[0].panes,
        {
          id: "pane-3",
          agentType: "codex",
          idle: { reason: "suspended" as const, at: "2026-07-11T00:00:00Z" },
          ...on("team-lost", "lead"),
        },
      ],
    };
    render({
      workspaces: [lost],
      idleBlocked: { "pane-3": "/repo/gone" },
      viewByWs: { "ws-1": { teamOpen: "team-lost" } },
    });
    act(() => present(document.querySelector<HTMLButtonElement>(".pane__card-role .dropdown__button"), "the .pane__card-role .dropdown__button element").click());
    const impl = present([...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find(
      (b) => b.textContent === "Implementer",
    ), "the matching element");
    act(() => impl.click());
    const startFresh = present([...document.querySelectorAll<HTMLButtonElement>(".pane__card-action")].find((b) =>
      b.textContent?.startsWith("Start fresh"),
    ), "the matching element");
    act(() => startFresh.click());
    // Asking for the role picked, by its id: the catalog seats it.
    expect(callbacks.onStartFresh).toHaveBeenCalledWith("ws-1", "pane-3", "impl");
    carried.byPane = new Map();
  });

  it("hides the cards while a team is open", () => {
    render({ workspaces: cards, viewByWs: { "ws-1": { teamOpen: "team-1" } } });
    expect(document.querySelector(".deck__teams")).toBeNull();
  });
});

describe("DeckStage — agent identity on the pane header", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  it("draws the catalog's brand mark with the agent label as tooltip", () => {
    const mark = { viewBox: "0 0 24 24", paths: [{ d: "M0 0h24v24H0z" }] };
    render({
      agents: [
        {
          id: "codex",
          label: "Codex",
          icon: mark,
          command: "codex",
          features: [],
          installed: true,
          path: null,
        },
      ],
    });
    const slot = present(document.querySelector<HTMLElement>(
      "[data-pane-id='pane-1'] .pane__agent",
    ), "the [data-pane-id='pane-1'] .pane__agent element");
    expect(slot.title).toBe("Codex");
    expect(present(slot.querySelector("path"), "the path element").getAttribute("d")).toBe(
      mark.paths[0].d,
    );
  });

  it("an agent whose plugin ships no mark gets the neutral fallback", () => {
    render();
    const slot = present(document.querySelector<HTMLElement>(
      "[data-pane-id='pane-1'] .pane__agent",
    ), "the [data-pane-id='pane-1'] .pane__agent element");
    expect(slot.querySelector("svg polyline")).not.toBeNull();
  });

  it("a pane launched in YOLO wears the standing warning chip; one asked for it but launched without, and a plain one, don't", () => {
    render({
      workspaces: [
        {
          ...workspaces[0],
          panes: [
            { id: "pane-1", agentType: "codex", yolo: true, ...on("team-1", "lead") },
            { id: "pane-2", agentType: "codex", ...on("team-1", "impl-1") },
            { id: "pane-3", agentType: "codex", yolo: true, ...on("team-1", "impl-2") },
          ],
        },
      ],
      specByPane: {
        "pane-1": { command: "codex", args: [], env: [], yolo: true },
        "pane-2": { command: "codex", args: [], env: [] },
        // Asked for YOLO, but its plan started it without (a bare launch).
        "pane-3": { command: "codex", args: [], env: [] },
      },
    });
    expect(document.querySelector("[data-pane-id='pane-3'] .pane__yolo")).toBeNull();
    const chip = present(document.querySelector<HTMLElement>(
      "[data-pane-id='pane-1'] .pane__yolo",
    ), "the [data-pane-id='pane-1'] .pane__yolo element");
    // Icon-only chip: the bolt svg is the visible mark, and the accessible
    // name comes from aria-label (title is only the sighted tooltip).
    expect(chip.querySelector("svg")).not.toBeNull();
    expect(chip.getAttribute("aria-label")).toBe("YOLO mode");
    expect(chip.title).toContain("without permission prompts");
    expect(
      document.querySelector("[data-pane-id='pane-2'] .pane__yolo"),
    ).toBeNull();
  });

  const teamLabel = (paneId: string) =>
    present(document.querySelector<HTMLElement>(
      `[data-pane-id='${paneId}'] .pane__role-text`,
    ), "the element matching `[data-pane-id='${paneId}'] .pane__role-text`").textContent;

  it("names each pane's team once the deck runs more than one", () => {
    // Reported live: two teams up, two panes both badged `lead`, and the
    // deck offering nothing to tell which lead led which. The role is only
    // an identity inside ONE team, so the deck — the only level that can
    // see the other team — is what settles this.
    render({
      workspaces: [
        {
          ...workspaces[0],
          panes: [
            { id: "pane-1", agentType: "codex", team: { roleId: null, teamId: "team-1", role: "lead" } },
            { id: "pane-2", agentType: "codex", team: { roleId: null, teamId: "team-2", role: "lead" } },
          ],
          teams: [
            { ...team("team-1", "/repo"), name: "api" },
            { ...team("team-2", "/repo/wt"), name: "web" },
          ],
        },
      ],
    });
    expect(teamLabel("pane-1")).toBe("lead · api");
    expect(teamLabel("pane-2")).toBe("lead · web");
  });

  it("leaves the role bare while one team runs, however many wear it", () => {
    // The other half of the same rule. One team means its name is the same
    // word under every badge — width spent on a word that distinguishes
    // nothing, in a header that sheds whole chips when it runs out.
    render({
      workspaces: [
        {
          ...workspaces[0],
          panes: [
            { id: "pane-1", agentType: "codex", team: { roleId: null, teamId: "team-1", role: "lead" } },
            { id: "pane-2", agentType: "codex", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
          ],
          teams: [{ ...team("team-1", "/repo"), name: "api" }],
        },
      ],
    });
    expect(teamLabel("pane-1")).toBe("lead");
    expect(teamLabel("pane-2")).toBe("impl-1");
    // The name is still one hover away, on every badge.
    expect(
      present(document.querySelector<HTMLElement>("[data-pane-id='pane-1'] .pane__role"), "the [data-pane-id='pane-1'] .pane__role element")
        .title,
    ).toContain("api");
  });

  it("a minimized pane's stand-in names its team and role in the hover details", () => {
    // The chip is a compact locator with no room for the team badge — the
    // hover details (and the accessible label) are where membership is read.
    render({ viewByWs: { "ws-1": { minimized: ["pane-2"] } } });
    // happy-dom reports zero widths, so the chip sits in the +N popover.
    act(() =>
      present(document
        .querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the .minimized-overflow__trigger element")
        .click(),
    );
    const chip = present(document.querySelector<HTMLButtonElement>(
      "[role='dialog'] .minimized--chip",
    ), "the [role='dialog'] .minimized--chip element");
    expect(chip.getAttribute("aria-label")).toBe("Show Codex 2, impl-1 on team team-1");

    act(() => chip.focus());
    expect(
      present(document.querySelector<HTMLElement>(".minimized-tooltip__team"), "the .minimized-tooltip__team element")
        .textContent,
    ).toContain("impl-1 on team team-1");
  });
});

describe("DeckStage — a maximized pane minimizes the rest", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
    for (const callback of Object.values(callbacks)) callback.mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  // happy-dom reports zero widths, so every tray chip lands in the +N
  // popover — the click target for a restore is the popover item.
  const overflowItems = () =>
    document.querySelectorAll<HTMLButtonElement>(
      "[role='dialog'] .minimized--chip",
    );
  const openOverflow = () =>
    act(() =>
      present(document
        .querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the .minimized-overflow__trigger element")
        .click(),
    );

  it("lists the panes a maximize hides in the tray, and empties when un-maximized", () => {
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    expect(
      present(document
        .querySelector<HTMLElement>("[data-pane-id='pane-2']"), "the [data-pane-id='pane-2'] element")
        .classList.contains("pane--hidden"),
    ).toBe(true);
    // Behind the one shown alone, by the name its header gives it.
    expect(shelfRows()).toEqual(["Behind Codex 1:", "Codex 2"]);

    render({ viewByWs: { "ws-1": {} } });
    expect(document.querySelector(".deck__tray")).toBeNull();
  });

  /** The chip asked for its pane shown, and for nothing else the stage
   * emits for a pane: no maximize, no minimize, no selection of its own. */
  const shownOnly = (paneId: string) => {
    expect(callbacks.onShowPane).toHaveBeenCalledExactlyOnceWith("ws-1", paneId);
    expect(callbacks.onMinimize).not.toHaveBeenCalled();
    expect(callbacks.onToggleFocus).not.toHaveBeenCalled();
    expect(callbacks.onSelectPane).not.toHaveBeenCalled();
  };

  it("asks for a maximize-hidden entry shown (tray), and nothing else", () => {
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    openOverflow();
    expect(overflowItems()).toHaveLength(1);
    expect(overflowItems()[0].textContent).toContain("Codex 2");

    act(() => overflowItems()[0].click());
    shownOnly("pane-2");
  });

  it("mixes explicit minimizes and maximize-hidden panes in the places' order, each chip asking for its own pane shown", () => {
    render({
      workspaces: [
        {
          ...workspaces[0],
          panes: [
            { id: "pane-1", agentType: "codex", ...on("team-1", "lead") },
            { id: "pane-2", agentType: "codex", ...on("team-1", "impl-1") },
            { id: "pane-3", agentType: "codex", ...on("team-1", "impl-2") },
          ],
        },
      ],
      specByPane: {
        "pane-1": { command: "codex", args: [], env: [] },
        "pane-2": { command: "codex", args: [], env: [] },
        "pane-3": { command: "codex", args: [], env: [] },
      },
      viewByWs: { "ws-1": { focus: ["pane-1"], minimized: ["pane-2"] } },
    });
    // Each says why it is there, its run's words once.
    expect(shelfRows()).toEqual(["Minimized:", "Codex 2", "Behind Codex 1:", "Codex 3"]);

    openOverflow();
    expect(overflowItems()).toHaveLength(2);
    expect(overflowItems()[0].textContent).toContain("Codex 2");
    expect(overflowItems()[1].textContent).toContain("Codex 3");

    // One act for either reason: the explicit minimize...
    act(() => overflowItems()[0].click());
    shownOnly("pane-2");

    // ...and the maximize-hidden one.
    callbacks.onShowPane.mockClear();
    openOverflow();
    act(() => overflowItems()[1].click());
    shownOnly("pane-3");
  });

});

describe("DeckStage — status frames across layouts", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    vi.mocked(AgentTerminal).mockClear();
    statusTracker = createAgentStatusTracker();
    statusTracker.registerNormalizer(
      "codex",
      (payload: unknown) =>
        statusEdge(payload),
    );
  });

  afterEach(() => {
    act(() => root.unmount());
    statusTracker = createAgentStatusTracker();
  });

  const render = (overrides: Record<string, unknown> = {}) =>
    act(() => root.render(stageElement(props(overrides), statusTracker)));

  const paneEl = (paneId: string) =>
    present(document.querySelector<HTMLElement>(`[data-pane-id='${paneId}']`), "the element matching `[data-pane-id='${paneId}']`");

  const reportEdge = (paneId: string, edge: AgentStatusEvent) =>
    act(() => statusTracker.report(paneId, { agent: "codex", edge }));

  it("keeps a stage-filling grid pane's rim for attention alone", () => {
    // Maximized by hand.
    render({ viewByWs: { "ws-1": { focus: ["pane-1"] } } });
    reportEdge("pane-1", { kind: "turn-start", at: 1 });
    expect(paneEl("pane-1").classList.contains("pane--frame-working")).toBe(
      false,
    );
    reportEdge("pane-1", { kind: "waiting", at: 2, reason: "permission" });
    expect(paneEl("pane-1").classList.contains("pane--frame-waiting")).toBe(
      true,
    );

    // The lone pane left on the grid reads the same.
    render({ viewByWs: { "ws-1": { minimized: ["pane-2"] } } });
    reportEdge("pane-1", { kind: "turn-start", at: 3 });
    expect(paneEl("pane-1").classList.contains("pane--frame-working")).toBe(
      false,
    );
    reportEdge("pane-1", { kind: "waiting", at: 4, reason: "question" });
    expect(paneEl("pane-1").classList.contains("pane--frame-waiting")).toBe(
      true,
    );
  });
});

describe("DeckStage — the page over the terminals", () => {
  let stage: ReturnType<typeof mountStage>;

  beforeEach(() => {
    stage = mountStage();
  });

  afterEach(() => {
    stage.unmount();
    delete document.documentElement.dataset.terminals;
  });

  it("paints nothing from a pane's body up to the root once the terminals show below the page", () => {
    // One box painted anywhere on that path covers the terminals beneath
    // every pane: a wrapper the stage or a pane gains is caught here.
    act(() => stage.root.render(stageElement(props({ selectedPaneId: "pane-1" }), statusTracker)));
    document.documentElement.dataset.terminals = "below";
    const bodies = [...document.querySelectorAll<HTMLElement>(".pane__body")];
    expect(bodies).toHaveLength(2);
    for (const body of bodies) {
      const painted: string[] = [];
      for (let box: HTMLElement | null = body; box !== null; box = box.parentElement) {
        if (!paintsNothing(getComputedStyle(box))) painted.push(`${box.tagName.toLowerCase()}.${box.className}`);
      }
      expect(painted).toEqual([]);
    }
    // And the walk reached the root through the stage's own boxes.
    expect(bodies[0].closest(".deck__workspace")?.parentElement).toBe(document.querySelector(".deck__stage"));
  });
});
