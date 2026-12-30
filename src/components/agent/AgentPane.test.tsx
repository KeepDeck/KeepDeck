// @vitest-environment happy-dom
import { act, createElement } from "react";
import { roleChoiceView } from "../../presentation/roleChoiceView";
import { START_FRESH_WORDS } from "../../presentation/startFreshView";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { roleById } from "../../domain/mail";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";

// The real AgentTerminal reaches the window's terminals and the session
// registry — irrelevant to the header. Stub it (as a spy: the provisioning
// cards must NOT mount a terminal) so the pane renders in isolation.
vi.mock("./AgentTerminal", () => ({
  AgentTerminal: vi.fn(() => null),
}));

// The pane READS its process state; it does not own it. Stand in for the
// session registry so a test can put a pane's process where it wants it.
const sessions = vi.hoisted(() => {
  // `message` carries a failed spawn's reason — the pane's only clue about a
  // program that never launched, so the stand-in has to be able to hold it.
  type State = { kind: string; code?: number | null; message?: string; session?: string | null };
  let state: State = { kind: "none" };
  const listeners = new Set<() => void>();
  return {
    read: () => state,
    put(next: State) {
      state = next;
      for (const listener of [...listeners]) listener();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
});
vi.mock("../../app/usePaneSessionState", async () => {
  const { useSyncExternalStore } = await import("react");
  return {
    usePaneSessionState: () => useSyncExternalStore(sessions.subscribe, sessions.read, sessions.read),
  };
});

import type { AgentStatusEvent } from "@keepdeck/plugin-api";
import type { PaneIdle } from "../../domain/deck";
import type { IntentOutcome } from "../../domain/lifecycle";
import { AgentTerminal } from "./AgentTerminal";
import {
  createPaneUsage,
  type PaneUsageStore,
  createAgentStatusTracker,
  type AgentStatusTracker,
} from "../../app/testing";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createPaneInputFocusController } from "../../presentation/paneInputFocusController";
import { AgentPane, type AgentPaneProps } from "./AgentPane";
import { paneBody, type PaneBody } from "../../domain/deck";
import { present } from "@keepdeck/plugin-api/testing";
import { edgeTimes, usageResult, statusEdge } from "../../testing/values.test-support";

/** The runtime slice AgentPane actually reads (its activity and ctx%
 * selectors). Fresh stores per test — the factories' whole point. */
let statusTracker: AgentStatusTracker = createAgentStatusTracker();
let usage: PaneUsageStore = createPaneUsage();
beforeEach(() => {
  statusTracker = createAgentStatusTracker();
  usage = createPaneUsage();
});

const baseProps = {
  paneId: "ws:1",
  title: "Claude 1",
  reach: { kind: "running" as const },
  visible: true,
  focused: false,
  hidden: false,
  selected: false,
  keyboardFocusEnabled: true,
  windowFocused: true,
  alone: true,
  solo: false,
  framePlace: { selected: false, fullBleed: false },
  place: null,
  form: null,
  onSelect: () => {},
  onGrab: () => {},
  onToggleFocus: () => {},
  minimize: null,
  onMinimize: () => {},
  keep: false,
  onKeep: () => {},
  onClose: () => {},
  onRename: () => {},
  onTitle: () => {},
};

const paneInputFocus = createPaneInputFocusController();

/**
 * The pane as the DECK mounts it: `body` derived from the same facts the deck
 * derives it from, unless a case pins one deliberately.
 *
 * The component takes the answer rather than re-deriving it, so a test that
 * passed `provisioning` with a stale `body` would describe a state nobody
 * produces — and get the blank body the component renders for one. Deriving
 * here keeps every case honest without repeating the deck's rule.
 */
function PaneUnderTest(
  props: Omit<AgentPaneProps, "body"> & { body?: PaneBody },
) {
  return createElement(
    AppRuntimeProvider,
    {
      runtime: { statusTracker, paneUsage: usage, paneInputFocus },
    },
    createElement(AgentPane, {
      ...props,
      body:
        props.body ??
        paneBody(
          // The card is the pane's TEAM's: a provisioning prop stands for a
          // team still creating its directory, with this pane on it; without
          // one the pane is on a team in a directory that stands.
          {
            teams: [
              props.provisioning
                ? { id: "team-1", name: "making", location: props.provisioning }
                : { id: "team-1", name: "root", location: { kind: "attached", cwd: "/repo" } },
            ],
          },
          {
            id: props.paneId,
            agentType: "claude",
            team: { roleId: null, teamId: "team-1", role: "lead" },
            ...(props.idle ? { idle: props.idle } : {}),
          },
          {
            agentAvailable: !props.unavailableAgent,
            hasPlan: true,
            planFailed: false,
          },
        ),
    }),
  );
}

// A death recorded by one test is not a fact about the next one.
afterEach(() => sessions.put({ kind: "none" }));

describe("AgentPane — the occupied-session card", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const mount = (overrides: Record<string, unknown> = {}) => {
    act(() =>
      root.render(
        createElement(PaneUnderTest, { ...baseProps, ...overrides }),
      ),
    );
    act(() => sessions.put({ kind: "exited", code: 1 }));
  };

  const card = () => document.querySelector(".pane__exit");
  const buttons = () =>
    Array.from(
      document.querySelectorAll<HTMLButtonElement>(".pane__exit-action"),
    );

  it("a LIVE registry answer names the background conversation and offers both choices", () => {    const onForkOccupied = vi.fn();
    const onDismissOccupied = vi.fn();
    mount({
      occupied: { registry: "live", name: "Fix the build" },
      onForkOccupied,
      onDismissOccupied,
    });
    expect(card()?.textContent).toContain("runs in the background");
    expect(card()?.textContent).toContain("Fix the build");
    // Two choices, fork primary (a copy keeps reporting to the deck). The
    // connect-through-the-CLI's-screen button is gone by demolition — its
    // absence is pinned here so it cannot silently return.
    expect(buttons().map((b) => b.textContent)).toEqual([
      "Fork a copy",
      "Leave it",
    ]);
    expect(document.body.textContent).not.toContain("Open in terminal");
    act(() => present(buttons()[0], "the first button").click());
    expect(onForkOccupied).toHaveBeenCalledTimes(1);
    act(() => present(buttons()[1], "the second button").click());
    expect(onDismissOccupied).toHaveBeenCalledTimes(1);
  });

  it("an UNKNOWN answer is worded honestly — and still erases nothing", () => {
    mount({ occupied: { registry: "unknown", name: null } });
    expect(card()?.textContent).toContain("may still run in the background");
    expect(card()?.textContent).toContain("could not be reached");
  });

  it("no occupied note: the ordinary exit card with its restart choices", () => {
    mount({ onRestart: vi.fn() });
    expect(card()?.textContent).toContain("Agent exited");
    expect(
      buttons().map((b) => b.textContent).some((t) => t === "Start agent"),
    ).toBe(true);
  });
});

describe("AgentPane — header badges", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("shows the context meter in the header from live pane usage", () => {
    usage.registerNormalizer(
      "claude",
      (payload) => usageResult(payload),
    );
    usage.report("ws:1", {
      agent: "claude",
      result: {
        account: null,
        pane: { agent: "claude", context: { usedPct: 82 }, reportedAt: 0 },
      },
    });
    act(() => root.render(createElement(PaneUnderTest,baseProps)));

    const ctx = document.querySelector<HTMLElement>(".pane__ctx");
    expect(ctx).not.toBeNull();
    expect(present(ctx, "the context chip").textContent).toBe("82%");
    // 82% is autocompact territory → amber, not calm.
    expect(present(ctx, "the context chip").className).toContain("pane__ctx--warn");
  });

  it("names which teammate this pane is, and shows nothing when it is none", () => {
    // Indicator only — membership is settled in the team dialog, where the
    // whole roster is visible. A header can say WHICH teammate this is; it
    // cannot answer "are these roles unique", which is the question that
    // decides whether a team works.
    act(() => root.render(createElement(PaneUnderTest, baseProps)));
    expect(document.querySelector(".pane__role")).toBeNull();

    act(() =>
      root.render(
        createElement(PaneUnderTest, {
          ...baseProps,
          team: { id: "team-1", name: "api", role: "impl-1" },
        }),
      ),
    );
    const badge = document.querySelector<HTMLElement>(".pane__role");
    expect(present(present(badge, "the badge").querySelector(".pane__role-text"), "the .pane__role-text element").textContent).toBe("impl-1");
    // The team name is the tooltip's job — the role is the address.
    expect(present(badge, "the badge").title).toContain("api");
  });

  it("shows no context meter when the pane reports no usage", () => {
    act(() => root.render(createElement(PaneUnderTest,baseProps)));
    expect(document.querySelector(".pane__ctx")).toBeNull();
  });

  it("hides the context meter on a non-live (idle) pane despite usage", () => {
    usage.registerNormalizer(
      "claude",
      (payload) => usageResult(payload),
    );
    usage.report("ws:1", {
      agent: "claude",
      result: {
        account: null,
        pane: { agent: "claude", context: { usedPct: 82 }, reportedAt: 0 },
      },
    });
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          body: "stopped" as PaneBody,
          idle: { reason: "waking", origin: "restore" } as const,
        }),
      ),
    );
    // A frozen ctx% must not read as live on a pane that isn't running.
    expect(document.querySelector(".pane__ctx")).toBeNull();
  });

  it.each([
    [
      "provisioning",
      {
        body: "provisioning" as PaneBody,
        provisioning: {
          kind: "provisioning" as const,
          intent: { repo: "/r", path: "/w/b", branch: "b", index: 1 },
        },
      },
    ],
    [
      "unavailable",
      {
        body: "agent-unavailable" as PaneBody,
        unavailableAgent: { kind: "no-plugin" as const, agent: "gemini" },
      },
    ],
    ["plan-pending", { body: "waiting" as PaneBody }],
  ] as const)(
    "hides the context meter on a %s pane despite usage",
    (_label, override) => {
      usage.registerNormalizer(
        "claude",
        (payload) => usageResult(payload),
      );
      usage.report("ws:1", {
        agent: "claude",
        result: {
          account: null,
          pane: { agent: "claude", context: { usedPct: 82 }, reportedAt: 0 },
        },
      });
      act(() =>
        root.render(createElement(PaneUnderTest,{ ...baseProps, ...override })),
      );
      expect(document.querySelector(".pane__ctx")).toBeNull();
    },
  );

  it("hides the context meter once the pane's process has exited", () => {
    usage.registerNormalizer(
      "claude",
      (payload) => usageResult(payload),
    );
    usage.report("ws:1", {
      agent: "claude",
      result: {
        account: null,
        pane: { agent: "claude", context: { usedPct: 82 }, reportedAt: 0 },
      },
    });
    vi.mocked(AgentTerminal).mockClear();
    act(() => root.render(createElement(PaneUnderTest,baseProps)));
    expect(document.querySelector(".pane__ctx")).not.toBeNull(); // live → shown
    // The PTY exits → the now-frozen ctx% must go.
    act(() => sessions.put({ kind: "exited", code: 0 }));
    expect(document.querySelector(".pane__ctx")).toBeNull();
  });

  it("can receive restored focus without entering the tab order", () => {
    act(() => root.render(createElement(PaneUnderTest,baseProps)));

    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='ws:1']"), "the [data-pane-id='ws:1'] element");
    expect(pane.tabIndex).toBe(-1);
    act(() => pane.focus());
    expect(document.activeElement).toBe(pane);
  });
});

describe("AgentPane — activity badge", () => {
  let host: HTMLElement;
  let root: Root;
  let edgeAt: () => number;

  beforeEach(() => {
    edgeAt = edgeTimes();
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    statusTracker.registerNormalizer(
      "claude",
      (payload: unknown) =>
        statusEdge(payload),
    );
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const reportEdge = (edge: AgentStatusEvent) =>
    act(() => statusTracker.report("ws:1", { agent: "claude", edge }));

  it("shows a quiet working dot — no words, no rim; the label rides the tooltip", () => {
    act(() => root.render(createElement(PaneUnderTest, baseProps)));
    reportEdge({ kind: "turn-start", at: edgeAt() });

    const badge = document.querySelector<HTMLElement>(".pane__status");
    expect(badge).not.toBeNull();
    expect(present(badge, "the badge").className).toContain("pane__status--working");
    expect(present(badge, "the badge").title).toBe("Working · now");
    expect(document.querySelector(".pane__state")).toBeNull();
  });

  it("says, where its dot would be, that an agent launched without KeepDeck's setup cannot report", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest, {
          ...baseProps,
          unconnected: { cause: "plan-failed", error: "boom" },
        }),
      ),
    );
    const badge = present(document.querySelector<HTMLElement>(".pane__status"), "the badge");
    expect(badge.className).toContain("pane__status--unconnected");
    expect(badge.getAttribute("aria-label")).toBe("Not connected to KeepDeck");
    expect(badge.title).toContain("KeepDeck could not set this agent up: boom.");
    expect(document.querySelector(".pane__state")).toBeNull();
  });

  it("says the attention states in words beside the dot, and rims the pane", () => {
    act(() => root.render(createElement(PaneUnderTest, baseProps)));
    reportEdge({ kind: "waiting", at: edgeAt(), reason: "permission" });

    let badge = document.querySelector<HTMLElement>(".pane__status");
    // The tone class alone carries the hue (status.css owns the palette).
    expect(present(badge, "the badge").className).toContain("pane__status--waiting");
    expect(present(badge, "the badge").title).toBe("Needs approval · now");
    expect(present(document.querySelector(".pane__state"), "the .pane__state element").textContent).toBe("Needs approval");
    let pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-waiting");

    reportEdge({
      kind: "turn-failed",
      at: edgeAt(),
      error: "rate_limit",
      detail: "Weekly limit reached",
    });
    badge = document.querySelector<HTMLElement>(".pane__status");
    expect(present(badge, "the badge").className).toContain("pane__status--failed");
    // The label is said; the longer prose rides the tooltip.
    expect(present(document.querySelector(".pane__state"), "the .pane__state element").textContent).toBe("Rate limited");
    expect(present(badge, "the badge").title).toBe("Rate limited — Try again later. Weekly limit reached · now");
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-failed");
  });

  it("ranks the frame by the domain ladder — attention beats selection, working and done yield", () => {
    // A selected gridded pane: the selection frame shows until an
    // attention state takes it.
    act(() =>
      root.render(
        createElement(PaneUnderTest, {
          ...baseProps,
          framePlace: { selected: true, fullBleed: false },
        }),
      ),
    );
    let pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-selected");

    reportEdge({ kind: "waiting", at: edgeAt(), reason: "question" });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-waiting");
    expect(present(pane, "the pane").className).not.toContain("pane--frame-selected");

    // Done yields to selection on the selected pane…
    reportEdge({ kind: "turn-end", at: edgeAt() });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-selected");

    // …and shows on its own once the selection frame is gone.
    act(() => root.render(createElement(PaneUnderTest, baseProps)));
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-done");

    // Working frames on its own rung…
    reportEdge({ kind: "turn-start", at: edgeAt() });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-working");

    // …and yields to selection exactly like done does.
    act(() =>
      root.render(
        createElement(PaneUnderTest, {
          ...baseProps,
          framePlace: { selected: true, fullBleed: false },
        }),
      ),
    );
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-selected");
  });

  it("wears attention only when its place fills the whole stage — the rim says nothing else", () => {
    // A stage-filling pane: attention still frames…
    const fillsStage = { ...baseProps, framePlace: { selected: false, fullBleed: true } };
    act(() => root.render(createElement(PaneUnderTest, fillsStage)));
    reportEdge({ kind: "waiting", at: edgeAt(), reason: "permission" });
    let pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-waiting");

    // …but done and working don't — the pane's own header spells them out
    // in place, and a rim repeating them at the screen's edge is noise.
    reportEdge({ kind: "turn-end", at: edgeAt() });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).not.toContain("pane--frame-done");

    reportEdge({ kind: "turn-start", at: edgeAt() });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).not.toContain("pane--frame-working");

    // Selection has nothing to pick out from the whole stage either.
    act(() =>
      root.render(
        createElement(PaneUnderTest, {
          ...baseProps,
          framePlace: { selected: true, fullBleed: true },
        }),
      ),
    );
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).not.toContain("pane--frame-selected");

    // Attention pierces that rim exactly the same way.
    reportEdge({
      kind: "turn-failed",
      at: edgeAt(),
      error: "rate_limit",
      detail: "Weekly limit reached",
    });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-failed");
  });

  it("frames working and done by the stated place — chrome `solo` is not the stage", () => {
    // The regression this pins: `solo` is CHROME vocabulary (no maximize
    // control); whether a pane fills the stage is what `framePlace` says.
    // Told it does not, the pane keeps the frames a gridded pane wears.
    const row = { ...baseProps, solo: true };
    act(() => root.render(createElement(PaneUnderTest, row)));
    reportEdge({ kind: "turn-start", at: edgeAt() });
    let pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-working");

    reportEdge({ kind: "turn-end", at: edgeAt() });
    pane = document.querySelector<HTMLElement>(".pane");
    expect(present(pane, "the pane").className).toContain("pane--frame-done");
  });

  it("shows a calm dot before the first edge, and renders the tracker verbatim", () => {
    const dot = () => present(document.querySelector(".pane__status"), "the dot").className;
    act(() => root.render(createElement(PaneUnderTest, baseProps)));
    expect(dot()).toBe("pane__status pane__status--started");

    // The tracker is the single liveness authority: suspending a pane goes
    // through the orchestrator's retire, which CLEARS its activity — the
    // view renders whatever is left, deriving no gate of its own.
    reportEdge({ kind: "turn-start", at: 100 });
    act(() => statusTracker.clear("ws:1"));
    const idle: PaneIdle = { reason: "suspended", at: "2026-08-01T00:00:00Z" };
    act(() =>
      root.render(createElement(PaneUnderTest, { ...baseProps, idle, reach: { kind: "suspended" } })),
    );
    expect(dot()).toBe("pane__status pane__status--stopped");
    expect(document.querySelector(".pane--frame-working")).toBeNull();
  });
});

describe("AgentPane — provisioning cards", () => {
  let host: HTMLElement;
  let root: Root;

  const creating = {
    kind: "provisioning" as const,
    intent: { repo: "/repo", path: "/wt/deck-2", branch: "kd/deck/2", index: 2 },
  };

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("renders the creating card — location line, animation, and NO terminal", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{ ...baseProps, provisioning: creating }),
      ),
    );

    expect(document.body.textContent).toContain("Creating worktree…");
    // The intent's branch and target folder, on one muted line.
    expect(document.body.textContent).toContain("kd/deck/2 · /wt/deck-2");
    expect(document.querySelector(".pane__provision-bar")).not.toBeNull();
    expect(document.querySelector(".pane__provision-pulse")).not.toBeNull();
    // No PTY may spawn until the worktree exists.
    expect(AgentTerminal).not.toHaveBeenCalled();
  });

  it("renders the failed card with the error and fires onRetryProvision", () => {
    const onRetryProvision = vi.fn();
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          provisioning: { ...creating, error: "fatal: boom" },
          onRetryProvision,
        }),
      ),
    );

    expect(document.body.textContent).toContain("Worktree failed");
    expect(document.body.textContent).toContain("fatal: boom");
    // Failed, not creating: the animation is gone.
    expect(document.querySelector(".pane__provision-bar")).toBeNull();
    expect(AgentTerminal).not.toHaveBeenCalled();

    const retry = document.querySelector<HTMLButtonElement>(
      ".pane__card-action",
    );
    expect(retry).not.toBeNull();
    expect(present(retry, "the retry button").textContent).toBe("Retry");
    act(() => present(retry, "the retry button").click());
    expect(onRetryProvision).toHaveBeenCalledTimes(1);
  });

});

describe("AgentPane — plan-error tile", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("says a plan refused for its model in words, not by its code", () => {
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, body: "plan-failed" as PaneBody, planError: "model-command-refused" })));
    expect(document.body.textContent).toContain("did not accept the chosen model");
    expect(document.body.textContent).not.toContain("model-command-refused");
  });

  it("renders the error tile (not 'Starting…') and fires onRetryPlan", () => {
    const onRetryPlan = vi.fn();
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          body: "plan-failed" as PaneBody,
          planError: "Enable the shared service.",
          onRetryPlan,
        }),
      ),
    );

    expect(document.body.textContent).toContain("Couldn't start this agent");
    expect(document.body.textContent).toContain("Enable the shared service.");
    // Not the waiting tile, and no terminal mounted.
    expect(document.body.textContent).not.toContain("Starting…");
    expect(AgentTerminal).not.toHaveBeenCalled();

    const retry =
      document.querySelector<HTMLButtonElement>(".pane__card-action");
    expect(retry).not.toBeNull();
    expect(present(retry, "the retry button").textContent).toBe("Try again");
    act(() => present(retry, "the retry button").click());
    expect(onRetryPlan).toHaveBeenCalledTimes(1);
  });

  it("shows the waiting card, not the error tile, when no build has failed", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{ ...baseProps, body: "waiting" as PaneBody }),
      ),
    );
    expect(document.body.textContent).not.toContain("Couldn't start this agent");
    expect(document.body.textContent).toContain("Starting…");
  });

  it("mounts no terminal while its plan is still building — mounting is what spawns", () => {
    // A resume's plan lands before its process starts: until then the pane
    // shows the waiting card, and nothing it could spawn exists.
    vi.mocked(AgentTerminal).mockClear();
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, body: "waiting" as PaneBody })));
    expect(AgentTerminal).not.toHaveBeenCalled();
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, body: "terminal" as PaneBody })));
    expect(AgentTerminal).toHaveBeenCalled();
  });
});

describe("AgentPane — the unavailable-agent card", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("blocks the terminal (the spawn) and names the missing agent", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          unavailableAgent: { kind: "no-plugin", agent: "gemini" },
        }),
      ),
    );

    expect(document.body.textContent).toContain("Agent unavailable");
    expect(document.body.textContent).toContain("gemini");
    expect(document.body.textContent).toContain("No plugin provides");
    // Mounting the terminal is what spawns — the card must prevent it.
    expect(AgentTerminal).not.toHaveBeenCalled();
  });

  it("names the missing CLI and the recovery gesture when the plugin is enabled but unavailable", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          unavailableAgent: {
            kind: "bin-missing",
            agent: "kimi",
            reason: 'agent "kimi" is not installed',
          },
        }),
      ),
    );

    // The exact composed sentence, not just substrings — a broken join or a
    // dropped suffix must fail this.
    expect(document.body.textContent).toContain(
      'agent "kimi" is not installed — install it, then re-enable the plugin in Settings → Plugins',
    );
    expect(document.body.textContent).not.toContain("No plugin provides");
    // The line ellipsizes in a narrow tile and the tail is the half that says
    // what to DO, so the tooltip has to carry the whole sentence. It used to
    // carry the agent's name, which is the one part still on screen.
    expect(
      document.querySelector<HTMLElement>(".pane__card-path")?.title,
    ).toBe(
      'agent "kimi" is not installed — install it, then re-enable the plugin in Settings → Plugins',
    );
    expect(AgentTerminal).not.toHaveBeenCalled();
  });

  it("wins over the idle tile — the card explains WHY nothing wakes", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          unavailableAgent: { kind: "no-plugin", agent: "gemini" },
          idle: { reason: "waking", origin: "restore" } as const,
        }),
      ),
    );

    expect(document.body.textContent).toContain("Agent unavailable");
    expect(document.body.textContent).not.toContain("Starting…");
  });
});

describe("AgentPane — its place on the grid", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    const host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("stands its tile where its place says, and takes no box without one", () => {
    const place = { left: "6px", top: "0px", width: "362px", height: "464px" };
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, place })));
    const pane = present(document.querySelector<HTMLElement>("[data-pane-id='ws:1']"), "the pane");
    expect([pane.style.left, pane.style.top, pane.style.width, pane.style.height]).toEqual(["6px", "0px", "362px", "464px"]);

    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, place: null, hidden: true })));
    expect([pane.style.left, pane.style.top, pane.style.width, pane.style.height]).toEqual(["", "", "", ""]);
    expect(pane.classList.contains("pane--hidden")).toBe(true);
  });
});

describe("AgentPane — where the keys go, said by its title", () => {
  let host: HTMLElement;
  let root: Root;
  /** Somewhere on the page outside the pane: a field of the bar, say. */
  let outside: HTMLButtonElement;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    outside = document.createElement("button");
    document.body.append(host, outside);
    root = createRoot(host);
    // The terminal stands in by its hole's input: what the keys go to.
    vi.mocked(AgentTerminal).mockImplementation(() => createElement("textarea", { "aria-label": "the hole's input" }));
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.mocked(AgentTerminal).mockReset();
  });

  /** The pane selected, one of two on the grid, the window the person's. */
  const render = (overrides: Partial<AgentPaneProps> = {}) =>
    act(() =>
      root.render(
        createElement(PaneUnderTest, { ...baseProps, selected: true, alone: false, ...overrides }),
      ),
    );
  const pane = () => present(document.querySelector<HTMLElement>("[data-pane-id='ws:1']"), "the pane");
  const input = () => present(document.querySelector<HTMLElement>("[aria-label=\"the hole's input\"]"), "the hole's input");
  const bar = () => present(document.querySelector<HTMLElement>(".pane__bar"), "the bar");
  const mark = () => present(document.querySelector(".pane__title"), "the title").className;
  /** A press on the bar, by `button`: whether it was let move the focus. */
  const press = (button: number, ctrlKey = false) =>
    bar().dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button, ctrlKey }));

  describe("on a pane whose terminal shows a session — its hole's input there to hold the keys", () => {
    beforeEach(() => sessions.put({ kind: "live", session: "session-1" }));

    it("is bold while the page's focus is in the pane, and dashed once it went out — and bold again when it comes back", () => {
      render();
      act(() => input().focus());
      expect(mark()).toBe("pane__title pane__title--here");

      act(() => outside.focus());
      expect(mark()).toBe("pane__title pane__title--away");

      act(() => input().focus());
      expect(mark()).toBe("pane__title pane__title--here");
    });

    it("keeps the focus in while it moves within the pane", () => {
      render();
      const title = present(document.querySelector<HTMLElement>(".pane__title"), "the title");
      title.tabIndex = -1;
      act(() => input().focus());
      act(() => title.focus());
      expect(mark()).toBe("pane__title pane__title--here");
    });

    it("is dashed while the focus is on the tile itself — where a press on its frame puts it, and a key reaches no terminal", () => {
      render();
      act(() => input().focus());
      act(() => pane().focus());
      expect(mark()).toBe("pane__title pane__title--away");

      act(() => input().focus());
      act(() => outside.focus());
      act(() => pane().focus());
      expect(mark()).toBe("pane__title pane__title--away");
    });

    it("is dashed while its header's menu holds the keys — laid over the page, out of the pane — and bold once Escape puts them back where they were", () => {
      render();
      act(() => input().focus());
      // The press that opens the menu leaves the focus where it is.
      expect(press(2)).toBe(false);
      act(() => {
        bar().dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
      });
      // The menu takes the keys by itself, drawn: nothing here puts them there.
      const item = present(document.querySelector<HTMLElement>("[role='menuitem']"), "the menu's first line");
      expect(document.activeElement).toBe(item);
      expect(mark()).toBe("pane__title pane__title--away");

      act(() => item.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
      expect(document.querySelector("[role='menu']")).toBeNull();
      expect(document.activeElement).toBe(input());
      expect(mark()).toBe("pane__title pane__title--here");
    });

    it("is dashed when the focus goes nowhere the page names — the window or a plugin's frame took it", () => {
      render();
      act(() => input().focus());
      act(() => input().blur());
      expect(mark()).toBe("pane__title pane__title--away");
    });

    it("is dashed while the window is not the person's, or something covers the stage, the focus in the pane", () => {
      render({ windowFocused: false });
      act(() => input().focus());
      expect(mark()).toBe("pane__title pane__title--away");
      render({ windowFocused: true, keyboardFocusEnabled: false });
      expect(mark()).toBe("pane__title pane__title--away");
      render();
      expect(mark()).toBe("pane__title pane__title--here");
    });
  });

  it("keeps the focus where it is on every press on its header — the one that opens its menu, the right button or Control with the left, and one that grabs the tile", () => {
    render();
    expect(press(2)).toBe(false);
    expect(press(0, true)).toBe(false);
    expect(press(0)).toBe(false);
    expect(press(1)).toBe(false);
  });

  it("leaves the keys in the terminal through a press on its header, and a key after it goes there", () => {
    sessions.put({ kind: "live", session: "session-1" });
    render();
    act(() => input().focus());
    /** A press on the title as a browser presses it: unless its mousedown
     * is cancelled, the focus leaves the input for the tile. */
    const title = present(document.querySelector<HTMLElement>(".pane__title"), "the title");
    act(() => {
      title.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true }));
      const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
      if (title.dispatchEvent(down)) pane().focus();
    });
    expect(document.activeElement).toBe(input());
    expect(mark()).toBe("pane__title pane__title--here");
  });

  it("is bold on a selected pane with no input while the window is the person's and nothing covers it — wherever the page's focus is", () => {
    render();
    act(() => outside.focus());
    expect(mark()).toBe("pane__title pane__title--here");
    render({ keyboardFocusEnabled: false });
    expect(mark()).toBe("pane__title pane__title--away");
  });

  it("is quiet on a pane not selected, and plain with fewer than two on the grid", () => {
    render({ selected: false });
    expect(mark()).toBe("pane__title pane__title--dim");
    render({ alone: true });
    expect(mark()).toBe("pane__title");
  });
});

describe("AgentPane — minimize control", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const minimizeBtn = () =>
    document.querySelector<HTMLButtonElement>('[aria-label="Minimize Claude 1"]');

  it("shows the button only while the minimize rule refuses nothing, and fires it on click", () => {
    act(() => root.render(createElement(PaneUnderTest,{ ...baseProps, minimize: { kind: "lastVisible" } })));
    expect(minimizeBtn()).toBeNull();

    const onMinimize = vi.fn();
    act(() => root.render(createElement(PaneUnderTest,{ ...baseProps, onMinimize })));
    const btn = minimizeBtn();
    expect(btn).not.toBeNull();
    act(() => present(btn, "the btn").click());
    expect(onMinimize).toHaveBeenCalledTimes(1);
  });

  it("hides the button while the pane is maximized (restore first)", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{ ...baseProps, onMinimize: vi.fn(), focused: true }),
      ),
    );
    expect(minimizeBtn()).toBeNull();
  });
});

describe("AgentPane — what a press on its header does", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const minimizeBtn = () => document.querySelector<HTMLButtonElement>('[aria-label="Minimize Claude 1"]');
  /** The first `selector` of the pane. */
  const at = (selector: string) => present(document.querySelector<HTMLElement>(selector), selector);
  /** A press on `target` by `button`, as the browser sends it: the pointer
   * down, then its mousedown. */
  const pressOn = (target: HTMLElement, init: MouseEventInit = {}) =>
    act(() => {
      target.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, ...init }));
      target.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0, ...init }));
    });
  const clickOn = (target: HTMLElement) => act(() => void target.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 })));
  /** A mouse press on `target`: whether its default — the focus it moves — was kept from it. */
  const focusKept = (target: HTMLElement) => {
    const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    act(() => void target.dispatchEvent(event));
    return event.defaultPrevented;
  };

  it("selects nothing on a press on its header, and the tile on a click there; a press in its body selects it", () => {
    const onSelect = vi.fn();
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, onSelect })));
    pressOn(at(".pane__bar"));
    pressOn(at(".pane__title"));
    expect(onSelect).not.toHaveBeenCalled();
    clickOn(at(".pane__title"));
    expect(onSelect).toHaveBeenCalledTimes(1);
    pressOn(at(".pane__body"));
    expect(onSelect).toHaveBeenCalledTimes(2);
  });

  it("keeps the selection where it is through a press and a click on its minimize, which minimizes", () => {
    const onSelect = vi.fn();
    const onMinimize = vi.fn();
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, onSelect, onMinimize })));
    const minimize = present(minimizeBtn(), "minimize");
    pressOn(minimize);
    clickOn(minimize);
    expect(onMinimize).toHaveBeenCalledTimes(1);
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("hands its header's grab on — a left press off its controls — and no other press", () => {
    const onGrab = vi.fn();
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, onGrab })));
    pressOn(at(".pane__title"));
    expect(onGrab).toHaveBeenCalledTimes(1);
    // The element by identity: matched as an object, it is compared field by
    // field, the whole page with it.
    const grabbed = onGrab.mock.calls[0][0];
    expect(grabbed.type).toBe("pointerdown");
    expect(grabbed.target).toBe(at(".pane__title"));
    pressOn(present(minimizeBtn(), "minimize"));
    pressOn(at(".pane__bar"), { button: 2 });
    pressOn(at(".pane__bar"), { ctrlKey: true });
    pressOn(at(".pane__body"));
    expect(onGrab).toHaveBeenCalledTimes(1);
  });

  it("lets the field its name is renamed in take the focus, and a press there grabs nothing", () => {
    const onGrab = vi.fn();
    act(() => root.render(createElement(PaneUnderTest, { ...baseProps, onGrab })));
    act(() => void at(".pane__title").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    const field = at(".pane__rename");
    expect(document.activeElement).toBe(field);
    pressOn(field);
    expect(onGrab).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(field);
    // The field's own press keeps its default, the bar's does not.
    expect(focusKept(field)).toBe(false);
    expect(focusKept(at(".pane__identity"))).toBe(true);
  });
});

/** The machine took the restart: the card keeps its spinner until the
 * remount. A fake that answers nothing would hand the hook `undefined`. */
const RESTART_ACCEPTED: IntentOutcome = { kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } };

describe("AgentPane — manual restart after exit", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const mount = (overrides: Record<string, unknown> = {}) => {
    act(() =>
      root.render(createElement(PaneUnderTest,{ ...baseProps, ...overrides })),
    );
  };

  /** The process dies: the registry records it, and the terminal announces it
   *  so the once-per-death reactions still get their say. */
  const reportExit = (code: number | null, replayed = false) => {
    const calls = vi.mocked(AgentTerminal).mock.calls;
    const terminalProps = calls[calls.length - 1][0];
    act(() => {
      sessions.put({ kind: "exited", code });
      terminalProps.onExit?.(code, replayed);
    });
  };

  const actionButtons = () =>
    Array.from(
      document.querySelectorAll<HTMLButtonElement>(".pane__exit-action"),
    );

  it("says the exit in a strip at the foot of the body, under the terminal it leaves in view", () => {
    // Not a card over the dead terminal: the strip follows the terminal in the
    // body's flow, so the terminal ends above it and its last output stays
    // readable and scrollable (the column itself is pane.css's, pinned in
    // pane.test.ts).
    vi.mocked(AgentTerminal).mockImplementation(() => createElement("div", { className: "terminal-pane" }));
    try {
      mount({ onRestart: vi.fn() });
      reportExit(3);
      const body = present(document.querySelector(".pane__body"), "the pane's body");
      expect(Array.from(body.children, (child) => child.className)).toEqual(["terminal-pane", "pane__exit"]);
    } finally {
      // Back to the stand-in's own nothing for the cases after this one.
      vi.mocked(AgentTerminal).mockReset();
    }
  });

  it("counts its terminal by its tile's form, and by its box while the exit strip stands under it", () => {
    const form = { widthOf: 0.5, widthPx: -11, heightOf: 1, heightPx: -36 };
    const lastForm = () => {
      const calls = vi.mocked(AgentTerminal).mock.calls;
      return calls[calls.length - 1][0].form;
    };
    mount({ onRestart: vi.fn(), form });
    expect(lastForm()).toBe(form);
    // The strip takes a row the tile's form does not know: counted by the
    // form, the last lines would go under it.
    reportExit(0);
    expect(document.querySelector(".pane__exit")).not.toBeNull();
    expect(lastForm()).toBeNull();
  });

  it("offers a way back from a spawn that FAILED, not just one that exited", () => {
    // A failed spawn leaves no process either, and the run sweep will not
    // re-acquire while the registry holds any state for the pane — so a card
    // that only knows "exited" left a pane whose program could not be launched
    // with no message and no Restart, recoverable only by closing it.
    mount({ onRestart: vi.fn() });
    act(() =>
      sessions.put({ kind: "failed", message: "spawn codex: ENOENT" }),
    );

    const card = document.querySelector(".pane__exit");
    expect(card).not.toBeNull();
    // Its own wording: nothing ran, so "exited" would be false.
    expect(card?.textContent).toContain("didn't start");
    // And the reason, which is the only clue the user gets.
    expect(card?.textContent).toContain("ENOENT");
    expect(actionButtons().map((b) => b.textContent)).toContain(
      "Start agent",
    );
  });

  it("forgets the exit when the pane stops — a resume must not come back veiled", () => {
    // Suspending is allowed on an exited pane, and neither suspend nor resume
    // remounts the component (no epoch bump, unlike a restart), so an exit the
    // pane remembered itself would paint over the terminal the resume just
    // brought back — with a Restart button that kills it again. It cannot: the
    // exit is the session registry's to report, and the suspend closes the
    // session, so there is nothing left to report.
    mount({ onRestart: vi.fn() });
    reportExit(0);
    expect(document.querySelector(".pane__exit")).not.toBeNull();

    // Suspended: the suspend's own teardown closes the PTY…
    act(() => sessions.put({ kind: "none" }));
    mount({
      onRestart: vi.fn(),
      idle: { reason: "suspended", at: new Date().toISOString() },
      onResume: vi.fn(),
    });
    expect(document.querySelector(".pane__exit")).toBeNull();

    // …and resuming leaves a clean, live pane.
    vi.mocked(AgentTerminal).mockClear();
    mount({ onRestart: vi.fn() });
    expect(document.querySelector(".pane__exit")).toBeNull();
    expect(actionButtons()).toHaveLength(0);
    expect(AgentTerminal).toHaveBeenCalled();
  });

  it("shows no restart controls before exit and reports both exit-code forms", () => {
    mount({ onRestart: vi.fn() });

    expect(document.querySelector(".pane__exit")).toBeNull();
    expect(actionButtons()).toHaveLength(0);

    reportExit(17);
    expect(document.querySelector(".pane__exit")?.textContent).toContain(
      "exit code 17",
    );
    expect(actionButtons()).toHaveLength(1);

    reportExit(null);
    expect(document.querySelector(".pane__exit")?.textContent).toContain(
      "terminated",
    );
  });

  it("a replayed exit restores the card but never re-fires onExited", () => {
    const onExited = vi.fn();
    mount({ onExited, onRestart: vi.fn() });

    reportExit(137, true); // attachPane re-announcing after a remount
    expect(document.querySelector(".pane__exit")).not.toBeNull();
    expect(onExited).not.toHaveBeenCalled();

    reportExit(137, false); // the actual death does reach upstream
    expect(onExited).toHaveBeenCalledTimes(1);
    expect(onExited).toHaveBeenCalledWith(137);
  });

  it("a replayed spawn failure never re-fires onSpawnFailed — live only", () => {
    const onSpawnFailed = vi.fn();
    mount({ onSpawnFailed });
    const calls = vi.mocked(AgentTerminal).mock.calls;
    const terminalProps = calls[calls.length - 1][0];

    act(() => terminalProps.onSpawnError?.("ENOENT", true)); // remount replay
    expect(onSpawnFailed).not.toHaveBeenCalled();

    act(() => terminalProps.onSpawnError?.("ENOENT", false)); // the real failure
    expect(onSpawnFailed).toHaveBeenCalledTimes(1);
    expect(onSpawnFailed).toHaveBeenCalledWith("ENOENT");
  });

  it("uses Start when the machine offers only Wake", () => {
    const onRestart = vi.fn(async (): Promise<IntentOutcome> => RESTART_ACCEPTED);
    mount({ onRestart });
    reportExit(0);

    const buttons = actionButtons();
    expect(buttons.map((button) => button.textContent)).toEqual([
      "Start agent",
    ]);
    act(() => buttons[0].click());

    expect(onRestart).toHaveBeenCalledTimes(1);
    expect(onRestart).toHaveBeenCalledWith("start");
  });

  it("resumes from the primary action and offers an explicit fresh alternative", () => {
    const onRestart = vi.fn(async (): Promise<IntentOutcome> => RESTART_ACCEPTED);
    mount({ resumeSessionId: "sess-abc", canStartFresh: true, onRestart });
    reportExit(2);

    const buttons = actionButtons();
    expect(buttons.map((button) => button.textContent)).toEqual([
      "Start agent",
      "Start new session",
    ]);
    act(() => buttons[0].click());

    expect(onRestart).toHaveBeenCalledTimes(1);
    expect(onRestart).toHaveBeenCalledWith("start");
  });

  it("uses fresh mode from the secondary action", () => {
    const onRestart = vi.fn(async (): Promise<IntentOutcome> => RESTART_ACCEPTED);
    mount({ resumeSessionId: "sess-abc", canStartFresh: true, onRestart });
    reportExit(2);

    act(() => actionButtons()[1].click());

    expect(onRestart).toHaveBeenCalledExactlyOnceWith("fresh");
  });

  it("offers a new session alone when Wake is blocked and there is no binding", () => {
    const onRestart = vi.fn(async (): Promise<IntentOutcome> => RESTART_ACCEPTED);
    mount({ canStart: false, canStartFresh: true, onRestart });
    reportExit(2);

    expect(actionButtons().map((button) => button.textContent)).toEqual(["Start new session"]);
    act(() => actionButtons()[0].click());

    expect(onRestart).toHaveBeenCalledTimes(1);
    expect(onRestart).toHaveBeenCalledWith("fresh");
  });

  it("guards an in-flight restart from repeated clicks", () => {
    const pending = new Promise<IntentOutcome>(() => {});
    const onRestart = vi.fn(() => pending);
    mount({ resumeSessionId: "sess-abc", canStartFresh: true, onRestart });
    reportExit(0);

    const primary = actionButtons()[0];
    act(() => {
      primary.click();
      primary.click();
    });

    expect(onRestart).toHaveBeenCalledTimes(1);
    expect(actionButtons().every((button) => button.disabled)).toBe(true);
    expect(actionButtons()[0].textContent).toBe("Starting…");
  });

  it("restores both choices when restart planning rejects", async () => {
    let rejectRestart: (reason: Error) => void = () => {};
    const pending = new Promise<IntentOutcome>((_resolve, reject) => {
      rejectRestart = reject;
    });
    const onRestart = vi.fn(() => pending);
    mount({ resumeSessionId: "sess-abc", canStartFresh: true, onRestart });
    reportExit(1);

    act(() => actionButtons()[0].click());
    expect(actionButtons().every((button) => button.disabled)).toBe(true);

    await act(async () => {
      rejectRestart(new Error("restart plan failed"));
      await Promise.resolve();
    });

    expect(actionButtons().every((button) => !button.disabled)).toBe(true);
    expect(actionButtons()[0].textContent).toBe("Start agent");
    expect(document.querySelector("[role='alert']")?.textContent).toBe(
      "Start failed",
    );
  });
});

describe("AgentPane — suspended / parked card", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const action = () =>
    document.querySelector<HTMLButtonElement>(".pane__card-action");

  it("shows when it was suspended, what resume will do, and fires onResume", () => {
    const onResume = vi.fn();
    const at = new Date(Date.now() - 2 * 3600_000).toISOString();
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "suspended", at } as const,
          resumeSessionId: "sess-abc",
          onResume,
        }),
      ),
    );

    expect(document.body.textContent).toContain("Suspended");
    expect(document.body.textContent).toContain("2h ago");
    expect(document.body.textContent).toContain("Resume session: sess-abc");
    // A suspended pane has no process — mounting a terminal would spawn one.
    expect(AgentTerminal).not.toHaveBeenCalled();

    expect(present(action(), "the action button").textContent).toBe("Resume");
    act(() => present(action(), "the action button").click());
    expect(onResume).toHaveBeenCalledTimes(1);
  });

  it("names the session it will resume, in full on hover", () => {
    const id = "0198e2f3-4a1b-7c9d-8e2f-1a2b3c4d5e6f";
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "suspended", at: new Date().toISOString() } as const,
          resumeSessionId: id,
          onResume: vi.fn(),
        }),
      ),
    );

    const line = present(document.querySelector<HTMLElement>(".pane__idle-session"), "the .pane__idle-session element");
    expect(line).not.toBeNull();
    expect(line.textContent).toBe(`Resume session: ${id}`);
    // The id is here TO BE COPIED, and the document baseline makes chrome
    // unselectable — so the line has to ask for the exception by name. Losing
    // this token is invisible without it: nothing else would fail.
    expect(line.classList.contains("kd-selectable")).toBe(true);
    // A uuid outgrows a narrow tile, so the line ellipsizes and carries the
    // whole id as its tooltip.
    expect(line.title).toBe(id);
    expect(
      document.querySelector(".pane__idle-session-id")?.textContent,
    ).toBe(id);
    // The wrappers a card is sized through, witnessed on the real pane:
    // `src/styles/pane.test.ts` asserts the min-width chain down this exact
    // nesting against a hand-written fixture, and without this its fixture
    // could outlive the markup and keep passing on shapes the app no longer
    // renders.
    expect(document.querySelector(".pane > .pane__body > .pane__card")).not.toBeNull();
  });

  it("shows the session id on a parked pane too — same promise, same evidence", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "parked" } as const,
          resumeSessionId: "sess-abc",
          onResume: vi.fn(),
        }),
      ),
    );
    expect(document.querySelector(".pane__idle-session")?.textContent).toBe(
      "Resume session: sess-abc",
    );
  });

  it("promises a FRESH session when the pane carries no binding", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "suspended", at: new Date().toISOString() } as const,
          resumeSessionId: null,
          onResume: vi.fn(),
        }),
      ),
    );

    expect(document.body.textContent).toContain("Starts a fresh session");
    expect(document.body.textContent).not.toContain("Resume session");
    expect(document.querySelector(".pane__idle-session")).toBeNull();
  });

  it("reads as never-started (not stale-dated) for a pane parked at launch", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "parked" } as const,
          onResume: vi.fn(),
        }),
      ),
    );

    // "Stopped" is the same word the launch setting uses for this state;
    // "Suspended" stays reserved for a pane the user stopped by hand.
    expect(document.body.textContent).toContain("Stopped");
    expect(document.body.textContent).not.toContain("Suspended");
    expect(document.body.textContent).not.toContain("ago");
    // Same verb as a suspended pane: one gesture, one word for it.
    expect(present(action(), "the action button").textContent).toBe("Resume");
  });

  it("keeps the transient restored tile free of a resume gesture", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "waking", origin: "restore" } as const,
          onResume: vi.fn(),
        }),
      ),
    );

    // The sweep is already waking it; a button would race that.
    expect(document.body.textContent).toContain("Starting…");
    expect(action()).toBeNull();
  });

  it("a parked pane resumes from the same button as a suspended one", () => {
    // Same branch in production, so the asymmetry would only ever be in the
    // tests — and the launch policy makes this the FIRST card most users see.
    const onResume = vi.fn();
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "parked" } as const,
          resumeSessionId: "sess-abc",
          onResume,
        }),
      ),
    );

    expect(document.querySelector(".pane--idle")).not.toBeNull();
    act(() => present(action(), "the action button").click());
    expect(onResume).toHaveBeenCalledTimes(1);
  });

  it("dims a pane that is staying down, never one on its way up", () => {
    const mountIdle = (idle: PaneIdle, blockedDir?: string) =>
      act(() =>
        root.render(
          createElement(PaneUnderTest,{ ...baseProps, idle, blockedDir }),
        ),
      );

    mountIdle({ reason: "suspended", at: new Date().toISOString() });
    expect(document.querySelector(".pane--idle")).not.toBeNull();

    mountIdle({ reason: "parked" });
    expect(document.querySelector(".pane--idle")).not.toBeNull();

    mountIdle({ reason: "waking", origin: "restore" });
    expect(document.querySelector(".pane--idle")).toBeNull();

    // Rising, but stuck there until the folder comes back — reads as stopped.
    mountIdle({ reason: "waking", origin: "manual" }, "/gone/worktree");
    expect(document.querySelector(".pane--idle")).not.toBeNull();
  });

  it("a gone folder still wins the card — that pane needs relocating, not resuming", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "suspended", at: new Date().toISOString() } as const,
          blockedDir: "/gone/worktree",
          onStartFresh: vi.fn(),
          onResume: vi.fn(),
        }),
      ),
    );

    expect(document.body.textContent).toContain("Folder is gone");
    expect(document.body.textContent).not.toContain("Suspended");
  });
});

describe("AgentPane — a refused resume explains itself", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    vi.mocked(AgentTerminal).mockClear();
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("says why on the card, beside the button that will be pressed again", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "suspended", at: new Date().toISOString() } as const,
          wakeError: "This agent can't prepare a resume plan.",
          resumeSessionId: "sess-abc",
          onResume: vi.fn(),
        }),
      ),
    );

    const note = document.querySelector(".pane__wake-error");
    expect(note?.textContent).toBe(
      "Couldn't resume — This agent can't prepare a resume plan.",
    );
    // The card is already a live region; a nested one has undefined behaviour.
    expect(note?.getAttribute("role")).toBeNull();
    // The gesture is still there — the note explains, it doesn't replace.
    expect(
      document.querySelector<HTMLButtonElement>(".pane__card-action")
        ?.textContent,
    ).toBe("Resume");
  });

  it("says nothing when there is nothing to explain", () => {
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "parked" } as const,
          onResume: vi.fn(),
        }),
      ),
    );
    expect(document.querySelector(".pane__wake-error")).toBeNull();
  });

  it("offers the non-destructive way out FIRST on a blocked pane", () => {
    // "Look again" and the idle card's "Resume" are the SAME gesture — asking
    // for the pane back — so they share one prop. Two props pointing at one
    // handler let a caller wire only one of them and leave the other dead.
    const onResume = vi.fn();
    const onStartFresh = vi.fn();
    act(() =>
      root.render(
        createElement(PaneUnderTest,{
          ...baseProps,
          idle: { reason: "suspended", at: new Date().toISOString() } as const,
          blockedDir: "/gone/worktree",
          onResume,
          onStartFresh,
        }),
      ),
    );

    const actions = Array.from(
      document.querySelectorAll<HTMLButtonElement>(".pane__card-action"),
    );
    // Order is the point: looking again costs nothing and keeps the session,
    // while starting fresh throws the binding away with the folder.
    expect(actions.map((b) => b.textContent)).toEqual([
      "Look again",
      "Start fresh in the workspace folder",
    ]);

    act(() => actions[0].click());
    expect(onResume).toHaveBeenCalledTimes(1);
    expect(onStartFresh).not.toHaveBeenCalled();

    act(() => actions[1].click());
    expect(onStartFresh).toHaveBeenCalledExactlyOnceWith(undefined);
  });

  it("asks for the role first when the pane's own cannot come along, and says why a move was refused", () => {
    const onStartFresh = vi.fn();
    act(() =>
      root.render(
        createElement(PaneUnderTest, {
          ...baseProps,
          idle: { reason: "suspended", at: new Date().toISOString() } as const,
          blockedDir: "/gone/worktree",
          wakeError: '"lead" is taken on that team',
          // The root's team has its lead already: the catalog offers what
          // the team is open to.
          startFreshRoles: { kind: "pick", roles: roleChoiceView([{ role: "impl", address: "impl-1" }], shipped.roles) },
          onStartFresh,
        }),
      ),
    );
    expect(present(document.querySelector(".pane__wake-error"), "the .pane__wake-error element").textContent).toContain('"lead" is taken on that team');
    expect(document.body.textContent).toContain(START_FRESH_WORDS.pickRole);
    const startFresh = () =>
      present([...document.querySelectorAll<HTMLButtonElement>(".pane__card-action")].find(
        (b) => b.textContent === START_FRESH_WORDS.action,
      ), "the matching element");
    expect(startFresh().disabled).toBe(true);

    act(() => present(document.querySelector<HTMLButtonElement>(".pane__card-role .dropdown__button"), "the .pane__card-role .dropdown__button element").click());
    const impl = present([...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find(
      (b) => b.textContent === present(roleById("impl"), "the role \"impl\"").label,
    ), "the matching element");
    act(() => impl.click());
    expect(startFresh().disabled).toBe(false);
    act(() => startFresh().click());
    expect(onStartFresh).toHaveBeenCalledExactlyOnceWith("impl");
  });

  it("keeps the pick through the catalog being asked again, and lets it go only when the answer excludes it", () => {
    const onStartFresh = vi.fn();
    const open = (roles: { role: string; address: string }[]) =>
      act(() =>
        root.render(
          createElement(PaneUnderTest, {
            ...baseProps,
            idle: { reason: "suspended", at: new Date().toISOString() } as const,
            blockedDir: "/gone/worktree",
            startFreshRoles: roles.length > 0 ? { kind: "pick", roles: roleChoiceView(roles, shipped.roles) } : { kind: "reading" },
            onStartFresh,
          }),
        ),
      );
    const startFresh = () =>
      present([...document.querySelectorAll<HTMLButtonElement>(".pane__card-action")].find((b) => b.textContent === START_FRESH_WORDS.action), "Start fresh");
    open([{ role: "impl", address: "impl-1" }]);
    act(() => present(document.querySelector<HTMLButtonElement>(".pane__card-role .dropdown__button"), "the role picker").click());
    act(() => present([...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) => b.textContent === "Implementer"), "Implementer").click());
    // The catalog is asked again — while it reads, Start fresh waits; once
    // it answers the same, the pick stands without a second one.
    open([]);
    expect(startFresh().disabled).toBe(true);
    open([{ role: "impl", address: "impl-1" }]);
    expect(startFresh().disabled).toBe(false);
    // An answer that excludes it is what lets it go.
    open([{ role: "reviewer", address: "reviewer-1" }]);
    expect(startFresh().disabled).toBe(true);
  });
});

it("takes the keyboard back when its agent's tasks go from under it", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  onTestFinished(() => act(() => root.unmount()));
  const ring = { fill: 50, tone: "working" as const, label: "In progress" };
  const row = (id: string) => ({ id, title: id, ring, holder: null, progress: null });
  const task = { id: "task-1", ring, progress: null, more: { text: "+1", label: "1 more under way" }, box: { head: "2 tasks under way", rows: [row("task-1"), row("task-2")] }, tip: [], label: "Open task-1" };
  const render = (over: Partial<AgentPaneProps>) => act(() => root.render(createElement(PaneUnderTest, { ...baseProps, ...over })));
  render({ task });
  act(() => host.querySelector<HTMLButtonElement>(".pane__task-more")?.click());
  expect(document.querySelector(".tasks__box")?.contains(document.activeElement)).toBe(true);
  expect(document.querySelector(".tasks__box .tasks__box-list")?.matches("[data-handoff]")).toBe(true);
  const { version } = paneInputFocus.getSnapshot();
  render({ task: null });
  expect(paneInputFocus.getSnapshot()).toEqual({ paneId: baseProps.paneId, version: version + 1 });
});
