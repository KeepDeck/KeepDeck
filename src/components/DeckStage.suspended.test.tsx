// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createWorkspaceInstance } from "../domain/workspaceInstance";

vi.mock("./agent/AgentTerminal", () => ({
  AgentTerminal: vi.fn(() => null),
}));
const sessions = vi.hoisted(() => ({ none: { kind: "none" } }));
vi.mock("../app/usePaneSessionState", () => ({
  usePaneSessionState: () => sessions.none,
}));

import { AgentTerminal } from "./agent/AgentTerminal";
import { present } from "@keepdeck/plugin-api/testing";
import {
  deckStageCallbacks,
  deckStageProps,
  stageElement,
  type DeckStageOverrides,
} from "./DeckStage.testSupport";

// Every pane on the workspace's one team, which the view below keeps open:
// the stage lays out the open team's members and nothing else.
const workspaces = [
  {
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "Workspace",
    folders: [{ id: "root", path: "/repo" }],
    worktreeBaseDir: null,
    teams: [{ id: "team-1", name: "team-1", location: { kind: "attached" as const, cwd: "/repo" } }],
    panes: [
      {
        id: "pane-1",
        agentType: "codex",
        session: { id: "session-1", boundAt: "2026-07-11T00:00:00Z" },
        team: { roleId: null, teamId: "team-1", role: "lead" },
      },
      { id: "pane-2", agentType: "codex", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
    ],
  },
];

/** A case's view with team-1 open underneath it. */
const openView = (viewByWs: Record<string, Record<string, unknown>> = {}) => ({
  "ws-1": { teamOpen: "team-1", ...viewByWs["ws-1"] },
});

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

describe("DeckStage — suspended agents", () => {
  let root: Root;
  const suspended = [
    {
      ...workspaces[0],
      panes: [
        {
          ...workspaces[0].panes[0],
          idle: { reason: "suspended" as const, at: "2026-07-25T09:00:00.000Z" },
        },
        workspaces[0].panes[1],
      ],
    },
  ];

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
    act(() => root.render(stageElement(props(overrides))));

  const openOnlyTrayEntry = () => {
    act(() =>
      present(document
        .querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the .minimized-overflow__trigger element")
        .click(),
    );
    return present(document.querySelector<HTMLButtonElement>(
      "[role='dialog'] .minimized--chip",
    ), "the [role='dialog'] .minimized--chip element");
  };

  it("keeps the stopped card in place and resumes only from its action", () => {
    render({ workspaces: suspended });
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(pane.textContent).toContain("Suspended");
    expect(vi.mocked(AgentTerminal).mock.calls.map((call) => call[0].paneId)).toEqual([
      "pane-2",
    ]);
    act(() => present(pane.querySelector<HTMLButtonElement>(".pane__card-action"), "the .pane__card-action element").click());
    expect(callbacks.onResumeAgent).toHaveBeenCalledWith("ws-1", "pane-1");
  });

  it("offers no Resume on the card of a pane the machine would not wake now", () => {
    render({ workspaces: suspended, paneActions: { "pane-1": { canWake: false, canStop: false, restart: null, suspendBlock: "busy" } } });
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(pane.textContent).toContain("Suspended");
    expect(pane.querySelector(".pane__card-action")).toBeNull();
  });

  /** A plan the machine holds as failed: its attempt, and its build. */
  const FAILED = { run: 4, build: { op: 5, index: 0 } };

  /** pane-1 still marked as rising, from `origin`. */
  const rising = (origin: "manual" | "restore") => [
    {
      ...workspaces[0],
      panes: [{ ...workspaces[0].panes[0], idle: { reason: "waking" as const, origin } }, workspaces[0].panes[1]],
    },
  ];

  it("says why on the card of a pane whose wake failed and could not be put back down, dims it, and offers Resume", () => {
    render({ workspaces: rising("manual"), wakeFailed: { "pane-1": "its folder could not be looked at" } });
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(pane.textContent).not.toContain("Starting…");
    expect(pane.textContent).toContain("its folder could not be looked at");
    expect(pane.classList.contains("pane--idle")).toBe(true);
    act(() => present(pane.querySelector<HTMLButtonElement>(".pane__card-action"), "the .pane__card-action element").click());
    expect(callbacks.onResumeAgent).toHaveBeenCalledWith("ws-1", "pane-1");
  });

  it("offers Try again for a plan the machine holds as failed, over a marker still saying the pane rises and over a plan left from before", () => {
    for (const specByPane of [{ "pane-2": { command: "codex", args: [], env: [] } }, undefined]) {
      callbacks.onRetryPlanBuild.mockClear();
      render({ workspaces: rising("restore"), failedPanes: { "pane-1": FAILED }, ...(specByPane ? { specByPane } : {}) });
      const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
      expect(pane.textContent).toContain("Couldn't start this agent");
      act(() => present(pane.querySelector<HTMLButtonElement>(".pane__card-action"), "the .pane__card-action element").click());
      expect(callbacks.onRetryPlanBuild).toHaveBeenCalledWith("pane-1", FAILED);
    }
    // Not marked at all, its old plan still held: the failure, not the
    // terminal.
    callbacks.onRetryPlanBuild.mockClear();
    vi.mocked(AgentTerminal).mockClear();
    render({ failedPanes: { "pane-1": FAILED } });
    expect(vi.mocked(AgentTerminal).mock.calls.map((call) => call[0].paneId)).not.toContain("pane-1");
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    act(() => present(pane.querySelector<HTMLButtonElement>(".pane__card-action"), "the .pane__card-action element").click());
    expect(callbacks.onRetryPlanBuild).toHaveBeenCalledWith("pane-1", FAILED);
  });

  it("keeps a parked pane's card by its marker, its plan failed or not", () => {
    const parked = [{ ...workspaces[0], panes: [{ ...workspaces[0].panes[0], idle: { reason: "parked" as const } }, workspaces[0].panes[1]] }];
    render({ workspaces: parked, failedPanes: { "pane-1": FAILED } });
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(pane.textContent).toContain("Stopped");
    expect(pane.textContent).not.toContain("Couldn't start this agent");
  });

  it("restores from the tray without resuming, then resumes from the card", () => {
    render({
      workspaces: suspended,
      viewByWs: { "ws-1": { suspendedTray: ["pane-1"] } },
    });
    expect(
      present(document
        .querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element")
        .classList.contains("pane--hidden"),
    ).toBe(true);
    const trayEntry = openOnlyTrayEntry();
    expect(present(trayEntry.previousElementSibling, "the chip's reason").textContent).toBe("Suspended:");
    expect(trayEntry.getAttribute("aria-label")).toBe("Show Codex 1, lead on team team-1");
    act(() => trayEntry.click());
    expect(callbacks.onShowPane).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-1");
    expect(callbacks.onResumeAgent).not.toHaveBeenCalled();

    render({
      workspaces: suspended,
      viewByWs: { "ws-1": { select: "pane-1" } },
    });
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element");
    expect(pane.classList.contains("pane--hidden")).toBe(false);
    expect(pane.textContent).toContain("Suspended");
    expect(document.querySelector(".deck__tray")).toBeNull();
    act(() => present(pane.querySelector<HTMLButtonElement>(".pane__card-action"), "the .pane__card-action element").click());
    expect(callbacks.onResumeAgent).toHaveBeenCalledWith("ws-1", "pane-1");
  });

  it("keeps tray placement addressable while an external resume is waking it", () => {
    const waking = [
      {
        ...workspaces[0],
        panes: [
          {
            ...workspaces[0].panes[0],
            idle: { reason: "waking" as const, origin: "manual" as const },
          },
          workspaces[0].panes[1],
        ],
      },
    ];
    render({
      workspaces: waking,
      viewByWs: { "ws-1": { suspendedTray: ["pane-1"] } },
    });

    expect(
      present(document
        .querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element")
        .classList.contains("pane--hidden"),
    ).toBe(true);
    // Where it is — asleep in the tray — whatever it is doing.
    const trayEntry = openOnlyTrayEntry();
    expect(present(trayEntry.previousElementSibling, "the chip's reason").textContent).toBe("Suspended:");
    act(() => trayEntry.click());
    expect(callbacks.onShowPane).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-1");
  });

  it("does not derive tray placement from the suspended marker alone", () => {
    render({ workspaces: suspended });
    expect(
      present(document
        .querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the [data-pane-id='pane-1'] element")
        .classList.contains("pane--hidden"),
    ).toBe(false);
    expect(document.querySelector(".deck__tray")).toBeNull();
  });

  it("says each chip's own reason when minimized and suspended agents share the tray", () => {
    // One shelf for both: each run says why its agents are there, so a
    // merely minimized agent is not called stopped, nor a stopped one
    // merely minimized.
    render({
      workspaces: suspended,
      viewByWs: {
        "ws-1": {
          minimized: ["pane-2"],
          suspendedTray: ["pane-1"],
        },
      },
    });
    expect(document.querySelector(".deck__grid-empty-title")?.textContent).toBe(
      "Every agent on this team is hidden",
    );
    act(() =>
      present(document.querySelector<HTMLButtonElement>(".minimized-overflow__trigger"), "the +N trigger").click(),
    );
    const list = present(document.querySelector("[role='dialog'] .minimized-overflow__list"), "the popover's list");
    expect([...list.children].map((row) => row.textContent)).toEqual(["Suspended:", "Codex 1", "Minimized:", "Codex 2"]);
    expect(document.querySelector(".deck__tray")?.textContent).not.toContain("Hidden");
  });

  it("asks the whole team back from the empty grid once every agent is in the tray", () => {
    const allDown = [
      {
        ...workspaces[0],
        panes: workspaces[0].panes.map((pane) => ({
          ...pane,
          idle: { reason: "suspended" as const, at: "2026-07-25T09:00:00.000Z" },
        })),
      },
    ];
    render({ workspaces: allDown, viewByWs: { "ws-1": { suspendedTray: ["pane-1", "pane-2"] } } });
    const door = present(
      document.querySelector<HTMLButtonElement>(".deck__grid-empty .deck__grid-empty-act"),
      "the empty grid's Resume",
    );
    expect(door.textContent).toBe("Resume 2 stopped agents");
    act(() => door.click());
    expect(callbacks.onResumeTeam).toHaveBeenCalledWith("ws-1", "team-1");
    expect(callbacks.onResumeAgent).not.toHaveBeenCalled();
  });

  it("offers no Resume over a grid whose agents are only minimized — they are running", () => {
    render({ viewByWs: { "ws-1": { minimized: ["pane-1", "pane-2"] } } });
    expect(document.querySelector(".deck__grid-empty-title")?.textContent).toBe(
      "Every agent on this team is minimized",
    );
    expect(document.querySelector(".deck__grid-empty-act")).toBeNull();
  });

  it("asks for a suspended pane's chip shown — one act, as every chip — and nothing else", () => {
    render({
      workspaces: suspended,
      viewByWs: { "ws-1": { suspendedTray: ["pane-1"] } },
    });
    const trayEntry = openOnlyTrayEntry();
    act(() => trayEntry.click());
    expect(callbacks.onShowPane).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-1");
    expect(callbacks.onResumeAgent).not.toHaveBeenCalled();
    expect(callbacks.onMinimize).not.toHaveBeenCalled();
    expect(callbacks.onToggleFocus).not.toHaveBeenCalled();
    expect(callbacks.onSelectPane).not.toHaveBeenCalled();
  });

  it("marks a durable stopped stand-in", () => {
    render({
      workspaces: suspended,
      viewByWs: { "ws-1": { minimized: ["pane-1"] } },
    });
    expect(openOnlyTrayEntry().classList.contains("minimized--frame-stopped")).toBe(true);
  });

  it("leaves a running stand-in unmarked", () => {
    render({ viewByWs: { "ws-1": { minimized: ["pane-1"] } } });
    expect(openOnlyTrayEntry().classList.contains("minimized--frame-stopped")).toBe(false);
  });

  it("does not mark a pane that is still waking", () => {
    const waking = [
      {
        ...workspaces[0],
        panes: [
          {
            ...workspaces[0].panes[0],
            idle: { reason: "waking" as const, origin: "restore" as const },
          },
          workspaces[0].panes[1],
        ],
      },
    ];
    render({
      workspaces: waking,
      viewByWs: { "ws-1": { minimized: ["pane-1"] } },
    });
    expect(openOnlyTrayEntry().classList.contains("minimized--frame-stopped")).toBe(false);
  });

  it("marks a waking pane that is blocked on a missing folder", () => {
    const waking = [
      {
        ...workspaces[0],
        panes: [
          {
            ...workspaces[0].panes[0],
            idle: { reason: "waking" as const, origin: "restore" as const },
          },
          workspaces[0].panes[1],
        ],
      },
    ];
    render({
      workspaces: waking,
      idleBlocked: { "pane-1": "/gone/worktree" },
      viewByWs: { "ws-1": { minimized: ["pane-1"] } },
    });
    expect(openOnlyTrayEntry().classList.contains("minimized--frame-stopped")).toBe(true);
  });

  it("shows only a local suspended pane's own session id", () => {
    render({ workspaces: suspended });
    expect(
      document.querySelector("[data-pane-id='pane-1'] .pane__idle-session-id")
        ?.textContent,
    ).toBe("session-1");

    render({
      workspaces: [
        {
          ...suspended[0],
          panes: [
            {
              ...suspended[0].panes[0],
              location: { kind: "remote", endpoint: "ws://vps:4500" },
            },
            suspended[0].panes[1],
          ],
        },
      ],
    });
    expect(document.querySelector(".pane__idle-session")).toBeNull();
    expect(document.body.textContent).toContain("Starts a fresh session");
  });
});
