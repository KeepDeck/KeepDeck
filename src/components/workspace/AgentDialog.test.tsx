// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AgentDialog } from "./AgentDialog";
import type { ModelPickDeps } from "./useModelPick";
import type { ModelsAnswer } from "../../ipc/generated/model-catalog/ModelsAnswer";
import {
  installResizeObserver,
  pinListViewport,
} from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { roleChoiceView } from "../../presentation/roleChoiceView";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import * as dirPresenceModule from "../history/useDirPresence";
import {
  createSessionIndexManager,
  type SessionIndexManager,
  type SessionIndexSnapshot,
} from "../../app/testing";
import type { AgentHistory } from "@keepdeck/plugin-api";
import type { HistorySource, ScanReport } from "../../app/historyScan";
import type {
  AgentDialogResult,
  DirectoryState,
  PathProbe,
  SessionPickRow,
} from "../../domain/agents";
import { present } from "@keepdeck/plugin-api/testing";

/** An agent that offers no list of models: the dialog shows no field of one. */
const NO_MODELS: ModelPickDeps = { lastModels: {}, askModels: async () => ({ kind: "notOffered" }) };

// The session picker is a windowed list: happy-dom lays nothing out, so
// its box is pinned at the stylesheet's height (180px) with a row's height.
const PICKER_PX = 180;
const PICK_ROW_PX = 47;
let restoreViewport: () => void = () => {};
beforeEach(() => {
  installResizeObserver();
  restoreViewport = pinListViewport("form__sessions", PICKER_PX, 400, PICK_ROW_PX);
});
afterEach(() => restoreViewport());

// The picker's resume gate probes directories via useDirPresence → the
// worktree ipc; pin it at the module seam (the dialog's PATH probe is a
// prop and stays unaffected).
const worktreeIpc = vi.hoisted(() => ({
  probeWorktree: vi.fn((_path: string) =>
    Promise.resolve({ exists: true, isWorktree: false, branch: null }),
  ),
}));
vi.mock("../../ipc/worktree", () => worktreeIpc);

// The dialog declares its index-freshness need through the runtime; pin the
// manager at the context seam (the real one lives in createAppRuntime and is
// referentially stable for the app's lifetime — the effect deps rely on it).
// `ref` lets the integration suite swap in a REAL manager; everyone else
// gets the inert stub.
const sessionIndex = vi.hoisted(() => {
  // Identity-stable on purpose — the dialog reads it through
  // useSyncExternalStore, and a fresh object per call is the loop the
  // UsageChips lesson warns about (bites the stub, not just the real thing).
  const snapshot: SessionIndexSnapshot = {
    scanning: false,
    revision: 0,
    invalidated: new Set(),
  };
  return {
    ensureFresh: vi.fn(),
    snapshot: () => snapshot,
    subscribe: () => () => {},
  };
});
const sessionIndexRef = vi.hoisted(
  (): { current: Pick<SessionIndexManager, "ensureFresh" | "snapshot" | "subscribe"> } => ({
    current: sessionIndex,
  }),
);
vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({
    directoryProbe: worktreeIpc,
    // Read per call: a test swaps the index in after the module is mocked.
    get sessionIndex() {
      return sessionIndexRef.current;
    },
  }));

// The dialog pulls the agent catalog via useAgents; pin one agent at the
// hook seam (the real hook would bootstrap the real plugin system). The
// YOLO support flag is swappable per test — the toggle's visibility gates
// on it.
const catalog = vi.hoisted(() => ({
  supportsYolo: true,
  supportsResume: true,
  supportsFork: true,
  // Extra installed agents beyond claude — empty by default so every existing
  // test sees a single-agent catalog; a test can add one to exercise the
  // cross-agent guard.
  extraAgents: [] as unknown[],
}));
vi.mock("../../app/useAgents", () => ({
  useAgents: () => ({
    agents: [
      {
        id: "claude",
        label: "Claude Code",
        icon: {
          viewBox: "0 0 24 24",
          paths: [{ d: "M0 0h24v24H0z", color: "#D97757" }],
        },
        command: "claude",
        features: [
          { id: "session.new", label: "New sessions" },
          ...(catalog.supportsResume
            ? [{ id: "session.resume", label: "Resume" }]
            : []),
          ...(catalog.supportsFork
            ? [{ id: "session.fork", label: "Fork" }]
            : []),
          { id: "session.history", label: "History" },
          ...(catalog.supportsYolo
            ? [{ id: "execution.yolo", label: "YOLO" }]
            : []),
        ],
        installed: true,
        path: null,
      },
      ...catalog.extraAgents,
    ],
    loading: false,
  }),
  resetAgentsCache: () => {},
}));

/** The member door, as every describe below but the location flow opens
 * it: a member of "api", whose directory is `/repo/wt` — the directory the
 * session fixtures were recorded in, so a resume finds its home. */
const MEMBER = {
  kind: "member" as const,
  teamId: "team-1",
  teamName: "api",
  cwd: "/repo/wt",
};

/** Probe results: an attachable worktree, a not-yet-existing dir, and a
 * non-empty non-worktree dir (blocked). */
const WORKTREE: PathProbe = { exists: true, isWorktree: true, empty: false, branch: "kd/ws/2" };
const MISSING: PathProbe = { exists: false, isWorktree: false, empty: false, branch: null };
const BLOCKED: PathProbe = { exists: true, isWorktree: false, empty: false, branch: null };

const pathInput = () =>
  present(document.querySelector<HTMLInputElement>('input[aria-label="Worktree path"]'), "element 'input[aria-label=\"Worktree path\"]'");
const branchInput = () =>
  document.querySelector<HTMLInputElement>('input[aria-label="Branch name"]');
const createBtn = () =>
  present(document.querySelector<HTMLButtonElement>(".form__create"), "element \".form__create\"");
/** The inline occupied-path actions are icon-only — find them by their label. */
const choiceBtn = (label: string) =>
  document.querySelector<HTMLButtonElement>(
    `.form__choice[aria-label="${label}"]`,
  );
const errorText = () => document.querySelector(".form__error")?.textContent;

/** Pick the member's role — nothing is picked for it, so a member dialog
 * that is to create anything has to. */
function pickRole(label: string) {
  act(() => present(document.querySelector<HTMLButtonElement>(".form__role-pick .dropdown__button"), "element \".form__role-pick .dropdown__button\"").click());
  const option = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find(
    (button) => button.textContent === label,
  );
  if (!option) throw new Error(`no role option "${label}"`);
  act(() => option.click());
}

/** Type into a controlled React input: set via the native setter (bypassing
 * React's value tracker) and fire a bubbling `input` event. */
function type(el: HTMLInputElement, text: string) {
  const set = present(present(Object.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    "value",
  ), "input value property descriptor").set, "input value setter");
  act(() => {
    set.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const submit = () =>
  act(() => {
    present(document
      .querySelector("form"), "element \"form\"")
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });

describe("AgentDialog worktree location flow", () => {
  let host: HTMLElement;
  let root: Root;
  let confirmed: AgentDialogResult[];

  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    confirmed = [];
    catalog.supportsResume = true;
    catalog.supportsFork = true;
    sessionIndex.ensureFresh.mockClear();
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
    catalog.supportsResume = true;
    catalog.supportsFork = true;
  });

  /** Let the debounced probe fire and its promise land. */
  const settleProbe = async () =>
    act(async () => {
      vi.advanceTimersByTime(250);
    });

  /** Mount prefilled with `/base/kd-ws-2`, which probes as a live worktree
   * and which the deck reports as blocked unless overridden; other paths
   * probe as new/missing. `occupancyOf` is the deck's answer to "does this
   * path pause the form" — a directory another team merely works in is NOT
   * one, so a shared directory is spelled here as no entry at all. The
   * base-branch options default to a small local list; `branches: null`
   * simulates an unavailable listing (the IPC rejected). */
  const mount = async (
    opts: {
      probeOf?: Record<string, PathProbe>;
      occupancyOf?: Record<string, DirectoryState>;
      branches?: string[] | null;
    } = {},
  ) => {
    const probeOf = opts.probeOf ?? { "/base/kd-ws-2": WORKTREE };
    const occupancyOf = opts.occupancyOf ?? { "/base/kd-ws-2": "held" as const };
    const branches = opts.branches === undefined ? ["develop", "main"] : opts.branches;
    return act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: { kind: "new-team" as const, suggestedName: "Team 3" },
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "/base/kd-ws-2",
          suggestedBranch: "kd/ws/2",
          probePath: async (p: string) => probeOf[p] ?? MISSING,
          listBranches: async () => {
            if (branches === null) throw new Error("git unavailable");
            return branches;
          },
          // The real derivation lives in useAgentDialog (tested there); this
          // fake mirrors its contract: canonical kd-ws-<n> folders map to
          // kd/ws/<n>, anything else implies its own folder name.
          branchForPath: async (p: string) => {
            const folder = p.slice(p.lastIndexOf("/") + 1);
            const m = /^kd-ws-(\d+)$/.exec(folder);
            return m ? `kd/ws/${m[1]}` : folder || null;
          },
          directoryAt: async (p: string): Promise<DirectoryState> => occupancyOf[p] ?? "free",
          nextFreeLocation: async () => ({ path: "/base/kd-ws-3", branch: "kd/ws/3" }),
          pickFolder: async () => null,
          searchSessions: async () => ({ rows: [], total: 0 }),
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: (r: AgentDialogResult) => confirmed.push(r),
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );
  };

  it("a directory another team works in does not block a team — it reads as a plain attach", async () => {
    // The deck answers no block for a directory a team merely works in
    // (`teamPathBlock`, pinned in the domain): teams share directories, and
    // the create asks the person whose it is. The form says what the path IS.
    await mount({ probeOf: { "/base/kd-ws-2": WORKTREE }, occupancyOf: {} });
    await settleProbe();
    expect(errorText()).toBeUndefined();
    expect(choiceBtn("Use next available")).toBeNull();
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed[0]?.location).toEqual({
      kind: "existing",
      path: "/base/kd-ws-2",
      branch: "kd/ws/2",
    });
  });

  it("a directory a team works in reads as an ATTACH even when the disk says it is gone", async () => {
    // The deck is the truer answer: the team is the thing being joined, and
    // the directory may be missing behind the app's back (or a plain folder a
    // `team.create` was pointed at). Asking the probe here offered the path
    // as a NEW worktree and then had the create refuse it — a dead end with a
    // message about a create that was not running.
    await mount({ probeOf: {}, occupancyOf: { "/base/kd-ws-2": "worked-in" } });
    await settleProbe();
    expect(errorText()).toBeUndefined();
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed[0]?.location).toMatchObject({
      kind: "existing",
      path: "/base/kd-ws-2",
    });
  });

  it("a directory a worktree create or removal holds blocks Create — no consent buys a second create", async () => {
    await mount({
      probeOf: {},
      occupancyOf: { "/base/kd-ws-2": "held" },
    });
    // Asked with the probe, and outranking it: nothing is there to attach
    // to that will stay, and git makes no second worktree on the path.
    await settleProbe();
    expect(errorText()).toBe("A worktree is still being created or removed there");
    expect(choiceBtn("Use next available")).toBeTruthy();
    expect(createBtn().disabled).toBe(true);
  });

  it("Use next available swaps in the free path and its branch", async () => {
    // Offered where the path is genuinely unusable — here a worktree create
    // is still heading for it.
    await mount({ probeOf: {}, occupancyOf: { "/base/kd-ws-2": "held" } });
    await settleProbe();
    await act(async () => present(choiceBtn("Use next available"), "Use next available button").click());
    expect(pathInput().value).toBe("/base/kd-ws-3");
    await settleProbe(); // free path probes as new → branch field appears
    expect(branchInput()?.value).toBe("kd/ws/3");
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed).toEqual([
      {
        agentType: "claude",
        name: "",
        location: {
          kind: "new",
          path: "/base/kd-ws-3",
          branch: "kd/ws/3",
          // The untouched base field carries the prefilled current branch.
          baseBranch: "main",
        },
        yolo: false,
        // The untouched team name carries the deck's suggestion.
        teamName: "Team 3",
      },
    ]);
  });

  it("a second shared directory is as usable as the first — nothing to re-consent to in the form", async () => {
    await mount({
      probeOf: { "/base/kd-ws-2": WORKTREE, "/base/kd-ws-4": WORKTREE },
      occupancyOf: {},
    });
    await settleProbe();
    expect(createBtn().disabled).toBe(false);
    type(pathInput(), "/base/kd-ws-4");
    await settleProbe();
    expect(errorText()).toBeUndefined();
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed[0]?.location).toMatchObject({
      kind: "existing",
      path: "/base/kd-ws-4",
    });
  });

  it("a blocked path offers Use next available — an error, but not a dead end", async () => {
    // The prefilled dir has files and isn't a worktree (e.g. a leftover
    // folder): no pane holds it, so the state comes from the probe.
    await mount({
      probeOf: { "/base/kd-ws-2": BLOCKED },
      occupancyOf: {},
    });
    await settleProbe();
    expect(errorText()).toBe(
      "Folder has files and isn't a worktree — pick a new or empty folder",
    );
    expect(choiceBtn("Use next available")).toBeTruthy();
    expect(choiceBtn("Attach anyway")).toBeNull(); // nothing to attach to
    expect(createBtn().disabled).toBe(true);
    await act(async () => present(choiceBtn("Use next available"), "Use next available button").click());
    expect(pathInput().value).toBe("/base/kd-ws-3");
    await settleProbe(); // free path probes as new → branch field appears
    expect(branchInput()?.value).toBe("kd/ws/3");
    expect(createBtn().disabled).toBe(false);
  });

  it("the branch follows the path's folder name while untouched", async () => {
    await mount({ probeOf: {}, occupancyOf: {} }); // prefill probes as new
    await settleProbe();
    expect(branchInput()?.value).toBe("kd/ws/2");
    type(pathInput(), "/base/kd-ws-7");
    await settleProbe();
    expect(branchInput()?.value).toBe("kd/ws/7");
    // A hand-named folder implies its own name as the branch.
    type(pathInput(), "/base/fix-login");
    await settleProbe();
    expect(branchInput()?.value).toBe("fix-login");
  });

  it("an edited branch stays the user's; reset re-attaches it to the path", async () => {
    await mount({ probeOf: {}, occupancyOf: {} });
    await settleProbe();
    type(present(branchInput(), "branch input"), "my/branch");
    type(pathInput(), "/base/kd-ws-5");
    await settleProbe();
    expect(branchInput()?.value).toBe("my/branch"); // the edit wins
    // ↺ resets to the branch the CURRENT path implies, not the open-time one…
    const reset = present(document.querySelector<HTMLButtonElement>(
      '[aria-label="Reset to the suggested branch"]',
    ), "element '[aria-label=\"Reset to the suggested branch\"]'");
    await act(async () => reset.click());
    expect(branchInput()?.value).toBe("kd/ws/5");
    // …and the branch follows the path again from here on.
    type(pathInput(), "/base/kd-ws-6");
    await settleProbe();
    expect(branchInput()?.value).toBe("kd/ws/6");
  });

  const baseInput = () =>
    document.querySelector<HTMLInputElement>('input[aria-label="Base branch"]');

  it("the base-branch picker exists only where a branch is CREATED", async () => {
    // Attaching to an existing worktree forks nothing — no base to pick.
    await mount({ probeOf: { "/base/kd-ws-2": WORKTREE }, occupancyOf: {} });
    await settleProbe();
    expect(baseInput()).toBeNull();
    // A free path creates a branch — the picker appears.
    type(pathInput(), "/base/kd-ws-9");
    await settleProbe();
    expect(baseInput()).not.toBeNull();
  });

  it("an unknown base blocks Create with its own error; a listed one passes", async () => {
    await mount({ probeOf: {}, occupancyOf: {} });
    await settleProbe();
    expect(createBtn().disabled).toBe(false);
    type(present(baseInput(), "base branch input"), "dev");
    expect(errorText()).toBe("No such local branch");
    expect(createBtn().disabled).toBe(true);
    type(present(baseInput(), "base branch input"), "develop");
    expect(errorText()).toBeUndefined();
    expect(createBtn().disabled).toBe(false);
  });

  it("prefills the repo's current branch; a pick rides the result, cleared means HEAD", async () => {
    await mount({ probeOf: {}, occupancyOf: {} });
    await settleProbe();
    // The field names its default outright — no placeholder to decode.
    expect(present(baseInput(), "base branch input").value).toBe("main");
    submit();
    type(present(baseInput(), "base branch input"), "develop");
    submit();
    type(present(baseInput(), "base branch input"), ""); // cleared = fork from the repo HEAD
    submit();
    expect(confirmed.map((r) => r.location)).toEqual([
      { kind: "new", path: "/base/kd-ws-2", branch: "kd/ws/2", baseBranch: "main" },
      { kind: "new", path: "/base/kd-ws-2", branch: "kd/ws/2", baseBranch: "develop" },
      { kind: "new", path: "/base/kd-ws-2", branch: "kd/ws/2", baseBranch: undefined },
    ]);
  });

  it("an unavailable branch list degrades to free text — never blocks the dialog", async () => {
    await mount({ probeOf: {}, occupancyOf: {}, branches: null });
    await settleProbe();
    type(present(baseInput(), "base branch input"), "anything-goes");
    expect(errorText()).toBeUndefined();
    expect(createBtn().disabled).toBe(false);
  });

  it("opens at full height: a prefilled path shows the fields before any probe", async () => {
    await mount({ probeOf: {}, occupancyOf: {} });
    // No settleProbe — the layout must not wait for the first probe.
    expect(branchInput()).not.toBeNull();
    expect(baseInput()).not.toBeNull();
    // …while Create still does: mid-probe nothing can be submitted.
    expect(createBtn().disabled).toBe(true);
    submit();
    expect(confirmed).toEqual([]);
  });

  it("editing the path keeps the fields mounted through the re-probe — no layout jump", async () => {
    await mount({ probeOf: {}, occupancyOf: {} });
    await settleProbe();
    expect(branchInput()).not.toBeNull();
    type(pathInput(), "/base/kd-ws-9");
    // Probe in flight ("Checking path…"): the fields hold their ground.
    expect(branchInput()).not.toBeNull();
    expect(baseInput()).not.toBeNull();
    expect(createBtn().disabled).toBe(true);
    await settleProbe();
    expect(branchInput()).not.toBeNull();
    expect(createBtn().disabled).toBe(false);
  });

  it("a path that settles as an existing worktree still drops the fields", async () => {
    await mount({ probeOf: { "/wt/other": WORKTREE }, occupancyOf: {} });
    await settleProbe();
    type(pathInput(), "/wt/other");
    expect(branchInput()).not.toBeNull(); // sticky while checking…
    await settleProbe();
    expect(branchInput()).toBeNull(); // …but the settled truth wins
    expect(baseInput()).toBeNull();
  });
});

describe("AgentDialog agent picker", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  it("each type button carries its agent's brand mark", async () => {
    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: null,
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => [],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions: async () => ({ rows: [], total: 0 }),
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );
    const button = present(document.querySelector(".form__agent-pick .dropdown__button"), "element \".form__agent-pick .dropdown__button\"");
    expect(button.textContent).toContain("Claude Code");
    const path = present(button.querySelector("svg path"), "element \"svg path\"");
    expect(path.getAttribute("fill")).toBe("#D97757");
    expect(path.getAttribute("d")).toBe("M0 0h24v24H0z");
  });
});

describe("AgentDialog YOLO toggle", () => {
  let host: HTMLElement;
  let root: Root;
  let confirmed: AgentDialogResult[];
  let flips: boolean[];

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    confirmed = [];
    flips = [];
    catalog.supportsYolo = true;
  });
  afterEach(() => {
    act(() => root.unmount());
    catalog.supportsYolo = true;
  });

  const mount = async (defaultYolo: boolean) => {
    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo,
          repo: null,
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => [],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions: async () => ({ rows: [], total: 0 }),
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: (r: AgentDialogResult) => confirmed.push(r),
          onCancel: () => {},
          onYoloChange: (on: boolean) => flips.push(on),
        }),
      ),
    );
    // A member takes a role, picked — never one picked for it.
    pickRole("Lead");
  };

  const checkbox = () =>
    document.querySelector<HTMLInputElement>(".form__yolo input");

  it("tells its owner each flip of the toggle, in order", async () => {
    await mount(true);
    act(() => present(checkbox(), "agent checkbox").click());
    act(() => present(checkbox(), "agent checkbox").click());
    expect(flips).toEqual([false, true]);
  });

  it("prefills from the global default and the result carries the choice", async () => {
    await mount(true);
    expect(checkbox()?.checked).toBe(true);
    submit();
    expect(confirmed).toMatchObject([{ yolo: true }]);
  });

  it("unticking overrides the global default per spawn", async () => {
    await mount(true);
    act(() => present(checkbox(), "agent checkbox").click());
    submit();
    expect(confirmed).toMatchObject([{ yolo: false }]);
  });

  it("ticking overrides it the other way", async () => {
    await mount(false);
    act(() => present(checkbox(), "agent checkbox").click());
    expect(checkbox()?.checked).toBe(true);
    submit();
    expect(confirmed).toMatchObject([{ yolo: true }]);
  });

  it("hidden — and never true — for an agent without YOLO support", async () => {
    catalog.supportsYolo = false;
    await mount(true);
    expect(checkbox()).toBeNull();
    submit();
    // A remembered tick must not leak through a non-supporting agent.
    expect(confirmed).toMatchObject([{ yolo: false }]);
  });
});

describe("AgentDialog start-from session picker", () => {
  let host: HTMLElement;
  let root: Root;
  let confirmed: AgentDialogResult[];

  const SESSIONS: SessionPickRow[] = [
    {
      handle: { agent: "claude", sessionId: "s-live", cwd: "/repo/wt", title: "auth bug" },
      mtime: 3,
    },
    {
      handle: { agent: "claude", sessionId: "s-gone", cwd: "/gone", title: "old work" },
      mtime: 2,
    },
    {
      handle: { agent: "claude", sessionId: "s-claimed", cwd: "/repo/wt", title: "busy" },
      mtime: 1,
    },
  ];

  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    confirmed = [];
    catalog.supportsResume = true;
    catalog.supportsFork = true;
    // A second agent, so the declaration test can actually SWITCH — without
    // it the Codex button doesn't exist and the switch assertion silently
    // no-ops (a green test proving nothing).
    catalog.extraAgents = [
      {
        id: "codex",
        label: "Codex",
        icon: { viewBox: "0 0 24 24", paths: [{ d: "M0 0h24v24H0z", color: "#fff" }] },
        command: "codex",
        features: [
          { id: "session.new", label: "New sessions" },
          { id: "session.resume", label: "Resume" },
          { id: "session.fork", label: "Fork" },
          { id: "session.history", label: "History" },
        ],
        installed: true,
        path: null,
      },
    ];
    sessionIndex.ensureFresh.mockClear();
    worktreeIpc.probeWorktree.mockImplementation((path: string) =>
      Promise.resolve({ exists: path !== "/gone", isWorktree: false, branch: null }),
    );
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
    catalog.supportsResume = true;
    catalog.supportsFork = true;
    catalog.extraAgents = [];
  });

  const mount = async (overrides: Record<string, unknown> = {}) => {
    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions: async () => ({ rows: SESSIONS, total: SESSIONS.length }),
          sessionClaim: (session: { sessionId: string }) => (session.sessionId === "s-claimed" ? ("running" as const) : null),
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: (r: AgentDialogResult) => confirmed.push(r),
          onCancel: () => {},
          onYoloChange: () => {},
          ...overrides,
        }),
      ),
    );
    // A member takes a role, picked — never one picked for it.
    pickRole("Lead");
  };


  const modeBtn = (label: string) =>
    present([...document.querySelectorAll<HTMLButtonElement>(".form__type")].find(
      (b) => b.textContent === label,
    ), "agent type button matching label");
  const rows = () => [...document.querySelectorAll<HTMLButtonElement>(".form__session")];
  /** Let the shared engine's search debounce (150ms) fire, its page land, and
   * the presence probes settle. */
  const settleSessions = async () => {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    await act(async () => {});
  };

  it("Resume lists sessions, locks the location away, and the result carries the pick", async () => {
    await mount();
    act(() => modeBtn("Resume").click());
    await settleSessions();

    expect(rows().map((r) => present(r.querySelector(".form__session-name"), "element \".form__session-name\"").textContent)).toEqual(
      ["auth bug", "old work", "busy"],
    );
    // Location is the recorded cwd — the whole worktree block is gone.
    expect(document.querySelector('input[aria-label="Worktree path"]')).toBeNull();
    // Nothing picked yet → Create gated.
    expect(createBtn().disabled).toBe(true);

    act(() => rows()[0].click());
    // The pane name follows the session title while untouched.
    expect(
      present(document.querySelector<HTMLInputElement>('input[aria-label="Agent name"]'), "element 'input[aria-label=\"Agent name\"]'").value,
    ).toBe("auth bug");
    expect(document.body.textContent).toContain("Resumes in /repo/wt");
    expect(createBtn().disabled).toBe(false);
    expect(createBtn().textContent).toBe("Resume session");
    submit();
    expect(confirmed).toMatchObject([
      {
        name: "auth bug",
        session: { mode: "resume", handle: { sessionId: "s-live" } },
      },
    ]);
  });

  const yoloBox = () =>
    present(document.querySelector<HTMLInputElement>(".form__yolo input"), "the YOLO toggle");

  it("starts the YOLO toggle as the picked session ran, until the person flips it", async () => {
    // The global preference is ON here, so a session KeepDeck never ran
    // (no `ranYolo`) is told apart from one known to have run without.
    const [live, gone, claimed] = SESSIONS;
    await mount({
      defaultYolo: true,
      searchSessions: async () => ({
        rows: [{ ...live, ranYolo: true }, { ...gone, ranYolo: false }, claimed],
        total: 3,
      }),
    });
    expect(yoloBox().checked).toBe(true);
    act(() => modeBtn("Fork").click());
    await settleSessions();
    // Nothing picked yet: the preference.
    expect(yoloBox().checked).toBe(true);
    act(() => rows()[1].click());
    expect(yoloBox().checked).toBe(false);
    act(() => rows()[0].click());
    expect(yoloBox().checked).toBe(true);
    act(() => rows()[2].click());
    expect(yoloBox().checked).toBe(true);

    // The person's own flip stands whatever is picked next.
    act(() => yoloBox().click());
    act(() => rows()[0].click());
    expect(yoloBox().checked).toBe(false);
    submit();
    expect(confirmed).toMatchObject([
      { yolo: false, session: { mode: "fork", handle: { sessionId: "s-live" } } },
    ]);
  });

  it("opens a preset as its source ran, and a fresh start from it returns to the preference", async () => {
    await mount({
      defaultYolo: false,
      preset: { mode: "fork", handle: SESSIONS[0].handle, ranYolo: true },
    });
    expect(yoloBox().checked).toBe(true);
    await act(async () => modeBtn("New session").click());
    expect(yoloBox().checked).toBe(false);
  });

  describe("the model a fresh member starts on", () => {
    const row = (id: string) => ({ id, label: id.toUpperCase(), efforts: [{ id: "low", label: "Low" }, { id: "high", label: "High" }] });
    const ready = (ids: string[], age: "fresh" | "refreshing", gap: "model" | null = null) =>
      ({ kind: "ready", catalog: { models: ids.map(row) }, age, gap }) as const;
    const field = (label: string) =>
      [...document.querySelectorAll<HTMLButtonElement>(".form__model-pick .dropdown__button")].find((button) =>
        button.parentElement?.textContent?.startsWith(`${label}:`),
      );
    const value = (label: string) => field(label)?.querySelector(".dropdown__label")?.textContent;
    const pick = async (label: string, option: string) => {
      act(() => present(field(label), `the ${label} field`).click());
      const row = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find((o) => o.textContent === option);
      await act(async () => present(row, `option ${option}`).click());
    };
    /** Lists that answer when the test says, and what they were asked. */
    const lists = () => {
      const asked: unknown[][] = [];
      const waiting: ((answer: ModelsAnswer) => void)[] = [];
      const askModels: ModelPickDeps["askModels"] = (...ask) => {
        asked.push(ask);
        return new Promise((resolve) => waiting.push(resolve));
      };
      const answer = (says: ModelsAnswer) => act(async () => present(waiting.shift(), "an ask").call(null, says));
      return { asked, answer, askModels };
    };

    it("opens on the last choice for the agent and sends what was picked instead", async () => {
      const { asked, answer, askModels } = lists();
      const last = { id: "one", effort: "high" };
      await mount({ models: { lastModels: { claude: last }, askModels } });
      expect([value("Model"), value("Effort")]).toEqual(["one", "high"]);
      expect(field("Model")?.disabled).toBe(true);
      await answer(ready(["one", "two"], "fresh"));
      expect(asked).toEqual([["claude", "held", last]]);

      await pick("Model", "TWO");
      await pick("Effort", "Low");
      // A resume takes no model; the pick is there again on the way back.
      await act(async () => modeBtn("Resume").click());
      expect(field("Model")).toBeUndefined();
      await act(async () => modeBtn("New session").click());
      expect([value("Model"), value("Effort")]).toEqual(["TWO", "Low"]);
      expect(asked).toHaveLength(1);
      submit();
      expect(confirmed.map((result) => result.modelChoice)).toEqual([{ id: "two", effort: "low" }]);
    });

    it("judges a pick made while a newer list is read by an answer about that pick", async () => {
      const { asked, answer, askModels } = lists();
      await mount({ models: { lastModels: { claude: { id: "one" } }, askModels } });
      await answer(ready(["one", "two", "three"], "refreshing"));
      await pick("Model", "TWO");
      await answer(ready(["one"], "fresh"));
      await pick("Model", "THREE");
      // About "two", which is not the pick any more: nothing is said by it.
      await answer(ready(["one"], "fresh", "model"));
      expect(value("Model")).toBe("THREE");
      expect(createBtn().disabled).toBe(false);
      await answer(ready(["one"], "fresh", "model"));
      expect(value("Model")).toBe("three, no longer offered");
      expect(createBtn().disabled).toBe(true);
      expect(asked.map(([, want, choice]) => [want, choice])).toEqual([
        ["held", { id: "one" }],
        ["fresh", { id: "one" }],
        ["held", { id: "two" }],
        ["held", { id: "three" }],
      ]);
      await pick("Model", "CLI's own settings");
      submit();
      expect(confirmed.map((result) => result.modelChoice)).toEqual([null]);
    });

    it("shows no field and sends nothing for an agent that offers no list", async () => {
      await mount();
      expect(field("Model")).toBeUndefined();
      submit();
      expect(confirmed).toHaveLength(1);
      expect(confirmed[0]).not.toHaveProperty("modelChoice");
    });
  });

  it("keeps the directory source array stable when the picker re-renders", async () => {
    const presenceSpy = vi.spyOn(dirPresenceModule, "useDirPresence");
    await mount();
    act(() => modeBtn("Resume").click());
    await settleSessions();

    const first = presenceSpy.mock.calls[presenceSpy.mock.calls.length - 1]?.[0];
    expect(first).toEqual(["/repo/wt", "/gone", "/repo/wt"]);

    // Re-render with the same session result. The hook is called again, but
    // its input must remain the same array: no filter → Set → sort walk is
    // allowed for an unrelated dialog render.
    await mount();
    const second = presenceSpy.mock.calls[presenceSpy.mock.calls.length - 1]?.[0];
    expect(second).toBe(first);
    presenceSpy.mockRestore();
  });

  it("a session recorded in another directory resumes nowhere here — it is forked into the team", async () => {
    // A member runs where its team runs. A resume runs where the session
    // was recorded, which for this row is another team; the copy is what
    // brings its work here.
    await mount({
      searchSessions: async () => ({
        rows: [
          {
            handle: { agent: "claude", sessionId: "s-away", cwd: "/other/wt", title: "elsewhere" },
            mtime: 1,
          },
        ],
        total: 1,
      }),
    });
    act(() => modeBtn("Resume").click());
    await settleSessions();
    expect(rows()[0].className).toContain("form__session--blocked");
    expect(rows()[0].textContent).toContain("recorded in another directory");
    act(() => rows()[0].click());
    expect(createBtn().disabled).toBe(true);

    act(() => modeBtn("Fork").click());
    await settleSessions();
    expect(rows()[0].className).not.toContain("form__session--blocked");
    act(() => rows()[0].click());
    expect(createBtn().disabled).toBe(false);
  });

  it("a session recorded with a trailing slash is still the team's directory — the deck's key, not the raw string", async () => {
    // The journal spells "/repo/wt/" where the team holds "/repo/wt"; the
    // landing puts that resume on THIS team, so the gate must not call it
    // elsewhere.
    await mount({
      searchSessions: async () => ({
        rows: [
          {
            handle: { agent: "claude", sessionId: "s-slash", cwd: "/repo/wt/", title: "same dir" },
            mtime: 1,
          },
        ],
        total: 1,
      }),
    });
    act(() => modeBtn("Resume").click());
    await settleSessions();
    expect(rows()[0].className).not.toContain("form__session--blocked");
    act(() => rows()[0].click());
    expect(createBtn().disabled).toBe(false);
  });

  it("un-resumable rows are dimmed with the reason, and picking one keeps Create gated", async () => {
    await mount();
    act(() => modeBtn("Resume").click());
    await settleSessions();

    const gone = rows()[1];
    const claimed = rows()[2];
    expect(gone.className).toContain("form__session--blocked");
    expect(gone.textContent).toContain("directory is gone — fork instead");
    expect(claimed.className).toContain("form__session--blocked");
    expect(claimed.textContent).toContain("already in a pane");

    act(() => gone.click());
    expect(createBtn().disabled).toBe(true);
    expect(errorText()).toContain("directory is gone");
  });

  it("an OUTSIDE-held row blocks resume with its own wording — and stays forkable", async () => {
    // The registry answer lands as a SECOND WAVE (opening is never delayed
    // by a CLI spawn): rows render first, the busy marking arrives after.
    await mount({
      liveOutside: async () => ({ ok: true, ids: new Set(["s-live"]) }),
    });
    act(() => modeBtn("Resume").click());
    await settleSessions();

    const busy = rows()[0];
    expect(busy.className).toContain("form__session--busy");
    expect(busy.textContent).toContain("running in the background");
    // DEMOLITION, both halves: the reason must no longer point at the
    // CLI's manager screen — and must still SAY something (fork remains
    // the way out, so the text names it).
    expect(busy.textContent).not.toContain("manager");
    expect(busy.textContent).toContain("fork a copy");
    act(() => busy.click());
    expect(createBtn().disabled).toBe(true);
    expect(errorText()).toContain("running in the background");

    // The same row is NOT blocked in fork mode — a busy session is exactly
    // what forking is the escape hatch for.
    act(() => modeBtn("Fork").click());
    await settleSessions();
    const forkRow = rows()[0];
    expect(forkRow.className).not.toContain("form__session--blocked");
  });

  it("same-titled rows render side by side — there is no fork badge to tell a copy by", async () => {
    // The `.meta.json` fork marker this badge rode on was subagent
    // machinery that never exists at session level; the badge is gone and
    // the honest state is: two rows, one title, nothing pretending to
    // distinguish them.
    await mount({
      searchSessions: async () => ({
        rows: [
          {
            handle: { agent: "claude", sessionId: "src", cwd: "/repo/wt", title: "auth bug" },
            mtime: 3,
          },
          {
            handle: { agent: "claude", sessionId: "copy", cwd: "/repo/wt", title: "auth bug" },
            mtime: 2,
          },
        ],
        total: 2,
      }),
    });
    act(() => modeBtn("Resume").click());
    await settleSessions();
    const names = rows().map(
      (r) => present(r.querySelector(".form__session-name"), "element \".form__session-name\"").textContent ?? "",
    );
    expect(names[0]).toBe("auth bug");
    expect(names[1]).toBe("auth bug");
  });

  it("Fork asks for no location — the copy lands in the team's directory — and takes exactly the sessions resume refuses", async () => {
    await mount();
    act(() => modeBtn("Fork").click());
    await settleSessions();

    // A member runs where its team runs: there is no home to pick.
    expect(document.querySelector('input[aria-label="Worktree path"]')).toBeNull();
    // No dimming in fork mode: these rows are what forking is FOR.
    expect(rows().every((r) => !r.className.includes("form__session--blocked"))).toBe(true);

    act(() => rows()[1].click()); // dir-gone — forkable
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed).toMatchObject([
      {
        location: { kind: "main" },
        session: { mode: "fork", handle: { sessionId: "s-gone" } },
      },
    ]);
  });

  it("backing out to New session ignores the stale pick", async () => {
    await mount();
    act(() => modeBtn("Resume").click());
    await settleSessions();
    act(() => rows()[0].click());
    act(() => modeBtn("New session").click());
    expect(createBtn().disabled).toBe(false);
    expect(createBtn().textContent).toBe("Add member");
    submit();
    expect(confirmed).toHaveLength(1);
    expect(confirmed[0].session).toBeUndefined();
  });

  it("only offers continuation modes implemented by the selected agent", async () => {
    catalog.supportsResume = false;
    catalog.supportsFork = true;
    await mount();

    const modes = [
      ...document.querySelectorAll<HTMLButtonElement>(".form__types button"),
    ].map((entry) => entry.textContent);
    expect(modes).toContain("New session");
    expect(modes).not.toContain("Resume");
    expect(modes).toContain("Fork");
  });

  it("declares the index need on open and again per agent switch — the manager decides the rest", async () => {
    await mount();
    expect(sessionIndex.ensureFresh).toHaveBeenCalledExactlyOnceWith("claude");

    act(() => modeBtn("Fork").click()); // any section change…
    expect(sessionIndex.ensureFresh).toHaveBeenCalledTimes(1); // …rescans nothing

    act(() => present(document.querySelector<HTMLButtonElement>(".form__agent-pick .dropdown__button"), "element \".form__agent-pick .dropdown__button\"").click());
    const codex = present([...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (o) => o.textContent === "Codex",
    ), "option \"Codex\"");
    act(() => codex.click());
    expect(sessionIndex.ensureFresh).toHaveBeenCalledTimes(2);
    expect(sessionIndex.ensureFresh).toHaveBeenLastCalledWith("codex");
  });
});

describe("AgentDialog start-from paging", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
  });

  const mkRows = (from: number, count: number): SessionPickRow[] =>
    Array.from({ length: count }, (_, i) => ({
      handle: {
        agent: "claude",
        sessionId: `s-${from + i}`,
        cwd: "/repo/wt",
        title: `session ${from + i}`,
      },
      mtime: 1000 - (from + i),
    }));

  const modeBtn = (label: string) =>
    present([...document.querySelectorAll<HTMLButtonElement>(".form__type")].find(
      (b) => b.textContent === label,
    ), "agent type button matching label");
  const sessionRows = () =>
    [...document.querySelectorAll<HTMLButtonElement>(".form__session")];
  // A scroll to the list's foot, as the hand does it: the window moves,
  // and its end is what asks for the next page.
  const scrollPickerToEnd = async () => {
    const list = present(document.querySelector<HTMLElement>(".form__sessions"), "element \".form__sessions\"");
    await act(async () => {
      list.scrollTop = list.scrollHeight - list.clientHeight;
      list.dispatchEvent(new Event("scroll"));
    });
    await act(async () => {});
  };

  it("pages the picker: pulls the next page at the loaded offset and shows the count", async () => {
    const calls: Array<{ limit: number; offset: number }> = [];
    // A first page of 50 with more behind it, then the 20-row tail — 70 total.
    const searchSessions = vi.fn(
      async (_agent: string, _query: string, limit: number, offset: number) => {
        calls.push({ limit, offset });
        return offset === 0
          ? { rows: mkRows(0, 50), total: 70 }
          : { rows: mkRows(50, 20), total: 70 };
      },
    );

    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions,
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );

    // Fork avoids the resume presence gate — the paging itself is the subject.
    act(() => modeBtn("Fork").click());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    await act(async () => {});

    // A page taller than the box asks for nothing until its end is reached.
    expect(calls).toEqual([{ limit: 50, offset: 0 }]);
    // Windowed: only the rows in view (and a few past them) are mounted.
    expect(sessionRows().length).toBeLessThan(50);

    // Scrolled to its foot, the list pulls the next page at the loaded
    // offset — before paging the list stopped at one page.
    await scrollPickerToEnd();
    expect(calls).toEqual([
      { limit: 50, offset: 0 },
      { limit: 20, offset: 50 },
    ]);
    await scrollPickerToEnd();
    const names = sessionRows().map((r) => present(r.querySelector(".form__session-name"), "element \".form__session-name\"").textContent);
    expect(names).toContain("session 69");
    // Everything loaded → the bare total; a partial load reads "N of 70".
    expect(document.querySelector(".form__sessions-count")?.textContent).toBe(
      "70",
    );
  });

  it("shows the partial 'X of N' count while more pages remain", async () => {
    // Page zero is 50 of 200; the fill-triggered next page never resolves, so
    // the list stays partial and the count must read loaded-of-total.
    const searchSessions = vi.fn(
      async (_a: string, _q: string, _l: number, offset: number) =>
        offset === 0
          ? { rows: mkRows(0, 50), total: 200 }
          : new Promise<{ rows: SessionPickRow[]; total: number }>(() => {}),
    );

    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions,
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );

    act(() => modeBtn("Fork").click());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    await act(async () => {});
    await scrollPickerToEnd();

    // The list a reader walks is named, and so is its loading tail.
    expect(document.querySelector('ul[role="list"][aria-label="Sessions"]')).not.toBeNull();
    expect(document.querySelector(".form__session-more")?.textContent).toBe(
      "Loading more sessions",
    );
    // hasMore is true (50 of 200) and the second page is still loading.
    expect(document.querySelector(".form__sessions-count")?.textContent).toBe(
      "50 of 200",
    );
    expect(document.querySelector(".form__session-more")).not.toBeNull();
  });

  it("the pager does not double-ask while a page rides — the end is reached again, the ask is not", async () => {
    // The second page never resolves (it "rides"); the window's end is
    // reached on every scroll — the in-flight guard must keep the ask at
    // exactly one, however many times it is.
    const calls: Array<{ limit: number; offset: number }> = [];
    const searchSessions = vi.fn(
      async (_a: string, _q: string, _l: number, offset: number) => {
        calls.push({ limit: 20, offset });
        return offset === 0
          ? { rows: mkRows(0, 50), total: 200 }
          : new Promise<{ rows: SessionPickRow[]; total: number }>(() => {});
      },
    );

    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions,
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );

    act(() => modeBtn("Fork").click());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    // The end reached again and again while the page rides — scrolls,
    // re-renders and microtask flushes, as the real dialog produces them.
    for (let i = 0; i < 3; i++) {
      await scrollPickerToEnd();
    }
    // Page zero + EXACTLY ONE next-page ask: the guard held.
    const nextAsks = calls.filter((c) => c.offset > 0);
    expect(nextAsks).toHaveLength(1);
  });

  it("a page shorter than the box pulls the next one by itself — no scroll can", async () => {
    const calls: number[] = [];
    const searchSessions = vi.fn(
      async (_a: string, _q: string, _l: number, offset: number) => {
        calls.push(offset);
        return offset === 0
          ? { rows: mkRows(0, 2), total: 4 }
          : { rows: mkRows(2, 2), total: 4 };
      },
    );

    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions,
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );

    act(() => modeBtn("Fork").click());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    await act(async () => {});

    expect(calls).toEqual([0, 2]);
    expect(sessionRows()).toHaveLength(4);
  });
});

describe("AgentDialog cross-agent pick guard", () => {
  let host: HTMLElement;
  let root: Root;
  let confirmed: AgentDialogResult[];

  // The picker keeps returning claude sessions even once codex is selected —
  // this mirrors the previous agent's rows still rendered during the search's
  // debounce window, where a click yields a cross-agent handle.
  const CLAUDE_SESSIONS: SessionPickRow[] = [
    {
      handle: { agent: "claude", sessionId: "s-c", cwd: "/repo/wt", title: "claude work" },
      mtime: 2,
    },
  ];

  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    confirmed = [];
    catalog.extraAgents = [
      {
        id: "codex",
        label: "Codex",
        icon: { viewBox: "0 0 24 24", paths: [{ d: "M0 0h24v24H0z", color: "#fff" }] },
        command: "codex",
        features: [
          { id: "session.new", label: "New sessions" },
          { id: "session.resume", label: "Resume" },
          { id: "session.fork", label: "Fork" },
          { id: "session.history", label: "History" },
        ],
        installed: true,
        path: null,
      },
    ];
  });
  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
    catalog.extraAgents = [];
  });

  const typeBtn = (text: string) =>
    present([...document.querySelectorAll<HTMLButtonElement>(".form__type")].find(
      (b) => b.textContent === text || b.textContent?.includes(text),
    ), "agent type button containing text");
  /** Pick an agent from the Agent list. */
  const pickAgent = (text: string) => {
    act(() => present(document.querySelector<HTMLButtonElement>(".form__agent-pick .dropdown__button"), "element \".form__agent-pick .dropdown__button\"").click());
    act(() =>
      present([...document.querySelectorAll<HTMLElement>('[role="option"]')]
        .find((o) => o.textContent?.includes(text)), "option containing text")
        .click(),
    );
  };

  const mount = () =>
    act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions: async () => ({
            rows: CLAUDE_SESSIONS,
            total: CLAUDE_SESSIONS.length,
          }),
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: (r: AgentDialogResult) => confirmed.push(r),
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );

  const settle = async () => {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    await act(async () => {});
  };

  const nameField = () =>
    present(document.querySelector<HTMLInputElement>('input[aria-label="Agent name"]'), "element 'input[aria-label=\"Agent name\"]'");

  const pickFirstRow = () =>
    act(() =>
      present(document.querySelector<HTMLButtonElement>(".form__session"), "element \".form__session\"").click(),
    );

  it("won't resume/fork a session whose agent differs from the selected agent", async () => {
    await mount();

    // Select codex, open Fork, pick the (claude) row.
    pickAgent("Codex");
    act(() => typeBtn("Fork").click());
    await settle();

    const row = present(document.querySelector<HTMLButtonElement>(".form__session"), "element \".form__session\"");
    expect(row.textContent).toContain("claude work");
    act(() => row.click());

    // Cross-agent click is ignored: no name prefill, Create stays gated, and
    // confirm carries no session.
    expect(nameField().value).toBe("");
    expect(createBtn().disabled).toBe(true);
    submit();
    expect(confirmed).toEqual([]);
  });

  it("drops an auto-filled name when the agent is switched", async () => {
    await mount();
    // On claude, pick a session in Fork mode → the Name auto-fills from its title.
    act(() => typeBtn("Fork").click());
    await settle();
    await pickFirstRow();
    expect(nameField().value).toBe("claude work");
    // Switching agents voids the pick — the untouched name goes with it.
    pickAgent("Codex");
    expect(nameField().value).toBe("");
  });

  it("keeps a hand-edited name across an agent switch", async () => {
    await mount();
    act(() => typeBtn("Fork").click());
    await settle();
    await pickFirstRow();
    type(nameField(), "my agent");
    pickAgent("Codex");
    expect(nameField().value).toBe("my agent");
  });
});

describe("remote gating (Experimental setting)", () => {
  let root: Root;
  // A remote-capable codex added to the mocked catalog via `extraAgents`.
  const codexRemote = {
    id: "codex",
    label: "Codex",
    command: "codex",
    features: [
      { id: "session.new", label: "New sessions" },
      {
        id: "target.remote",
        label: "Remote targets",
        parameters: { schemes: ["ws", "wss"] },
      },
    ],
    installed: true,
    path: null,
  };

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "element \"host\""));
  });

  afterEach(() => {
    act(() => root.unmount());
    catalog.extraAgents = []; // don't leak the codex entry into other suites
  });

  const mount = async (agent: string, remoteEnabled: boolean) => {
    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultAgentType: agent as AgentDialogResult["agentType"],
          defaultYolo: false,
          remoteEnabled,
          repo: null,
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions: async () => ({ rows: [], total: 0 }),
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );
    // A member takes a role, picked — never one picked for it.
    pickRole("Lead");
  };

  it("hides the Where option when the Experimental setting is off", async () => {
    catalog.extraAgents = [codexRemote];
    await mount("codex", false);
    // codex declares remote + schemes, but the setting is off → hidden.
    expect(document.body.textContent).not.toContain("Where");
    expect(document.body.textContent).not.toContain("Remote");
  });

  it("shows the Where option for a remote-capable agent when the setting is on", async () => {
    catalog.extraAgents = [codexRemote];
    await mount("codex", true);
    expect(document.body.textContent).toContain("Where");
    expect(document.body.textContent).toContain("Remote");
  });

  it("hides Where for a non-remote agent even with the setting on", async () => {
    // claude never declares remote → no Where, regardless of the setting.
    await mount("claude", true);
    expect(document.body.textContent).not.toContain("Where");
  });

  it("submits the typed endpoint as remoteEndpoint on Create", async () => {
    catalog.extraAgents = [codexRemote];
    const confirmed: AgentDialogResult[] = [];
    await act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "codex" as const,
          remoteEnabled: true,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: null,
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => [],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions: async () => ({ rows: [], total: 0 }),
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: (r: AgentDialogResult) => confirmed.push(r),
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );
    pickRole("Lead");
    // Remote is opt-in within the Where row (default Local) — click it to
    // reveal the endpoint field.
    const remoteBtn = present(Array.from(document.querySelectorAll("button")).find(
      (b) => b.textContent === "Remote",
    ), "button \"Remote\"");
    await act(async () => {
      remoteBtn.click();
    });
    const input = present(document.querySelector<HTMLInputElement>(
      'input[aria-label="Remote agent server endpoint"]',
    ), "element 'input[aria-label=\"Remote agent server endpoint\"]'");
    await act(async () => {
      type(input, "ws://vps:4500");
    });
    const create = present(document.querySelector<HTMLButtonElement>(".form__create"), "element \".form__create\"");
    expect(create.disabled).toBe(false);
    await act(async () => {
      create.click();
    });
    expect(confirmed).toHaveLength(1);
    expect(confirmed[0].remoteEndpoint).toBe("ws://vps:4500");
  });
});

describe("AgentDialog picker ↔ sessionIndexManager (integration)", () => {
  let host: HTMLElement;
  let root: Root;

  // The scan seam, handed to the real manager: batchy — one landed batch
  // fires immediately, the pass settles only when `finish()` says so (the
  // long first catch-up shape).
  const scan = vi.fn(
    (_sources: HistorySource[], _onBatch: () => void): Promise<ScanReport> => Promise.resolve({ dropped: [] }),
  );

  // The scan seam is mocked, so no store is ever read; the registry only
  // needs a history to exist per agent.
  const asHistory = (): AgentHistory => {
    const unread = () => Promise.reject(new Error("the scan is mocked"));
    return { listing: unread, describe: unread, content: unread, transcriptPage: unread };
  };

  /** The registry the real manager subscribes to: claude + codex stores. */
  const makeRegistry = () => {
    const listeners = new Set<() => void>();
    const contributions = [
      { entry: { id: "claude", history: asHistory() } },
      { entry: { id: "codex", history: asHistory() } },
    ];
    return {
      list: () => contributions,
      subscribe: (listener: () => void) => {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      },
    };
  };

  const rows = (n: number): SessionPickRow[] =>
    Array.from({ length: n }, (_, i) => ({
      handle: { agent: "claude", sessionId: `s-${i}`, cwd: "/repo", title: `t${i}` },
      mtime: 100 - i,
    }));

  let landBatch!: () => void;
  let finishScan!: () => void;

  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    catalog.supportsResume = true;
    catalog.supportsFork = true;
    scan.mockReset();
    // A pass that neither batches nor settles until the test drives it —
    // the long first catch-up shape, observed from outside.
    scan.mockImplementation(
      (_sources, onBatch) =>
        new Promise<ScanReport>((resolve) => {
          landBatch = onBatch;
          finishScan = () => resolve({ dropped: [] });
        }),
    );
    sessionIndexRef.current = createSessionIndexManager(makeRegistry(), { scan });
    catalog.extraAgents = [
      {
        id: "codex",
        label: "Codex",
        icon: { viewBox: "0 0 24 24", paths: [{ d: "M0 0h24v24H0z", color: "#fff" }] },
        command: "codex",
        features: [
          { id: "session.new", label: "New sessions" },
          { id: "session.resume", label: "Resume" },
          { id: "session.fork", label: "Fork" },
          { id: "session.history", label: "History" },
        ],
        installed: true,
        path: null,
      },
    ];
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.useRealTimers();
    sessionIndexRef.current = sessionIndex;
    catalog.extraAgents = [];
  });

  const mount = (searchSessions: ReturnType<typeof vi.fn>) =>
    act(async () =>
      root.render(
        createElement(AgentDialog, {
          defaultAgentType: "claude" as const,
          remoteEnabled: false,
          target: MEMBER,
          roles: roleChoiceView(shipped.openToNew, shipped.roles),
          defaultYolo: false,
          repo: { cwd: "/repo", branch: "main" },
          suggestedPath: "",
          suggestedBranch: "",
          probePath: async () => MISSING,
          listBranches: async () => ["main"],
          branchForPath: async () => null,
          directoryAt: async () => "free" as const,
          nextFreeLocation: async () => null,
          pickFolder: async () => null,
          searchSessions,
          sessionClaim: () => null,
          liveOutside: async () => ({ ok: true, ids: new Set<string>() }),
          models: NO_MODELS,
          onConfirm: () => {},
          onCancel: () => {},
          onYoloChange: () => {},
        }),
      ),
    );

  const modeBtn = (label: string) =>
    present([...document.querySelectorAll<HTMLButtonElement>(".form__type")].find(
      (b) => b.textContent === label,
    ), "agent type button matching label");

  const settle = async () => {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    await act(async () => {});
  };

  it("declares the need, scans the selected store, and fills the listing as batches land", async () => {
    const searchSessions = vi.fn(
      async (_a: string, _q: string, _l: number, _o: number) =>
        ({ rows: rows(2), total: 2 }) as const,
    );
    await mount(searchSessions);
    act(() => modeBtn("Fork").click());

    // The declaration ran the scan for the SELECTED agent's store only.
    expect(scan).toHaveBeenCalledTimes(1);
    const [sources] = present(scan.mock.calls[0], "the first scan");
    expect(sources.map((s) => s.agentId)).toEqual(["claude"]);

    // The mount query lists once…
    await settle();
    expect(searchSessions).toHaveBeenCalledTimes(1);

    // …then every landed batch and the settle bump the revision, and each
    // bump re-reads the listing's page-zero span without collapsing it.
    await act(async () => landBatch());
    await act(async () => {});
    expect(searchSessions).toHaveBeenCalledTimes(2);

    await act(async () => finishScan());
    await act(async () => {});
    expect(searchSessions).toHaveBeenCalledTimes(3);
    const last = searchSessions.mock.calls[searchSessions.mock.calls.length - 1];
    const [, , limit] = last;
    expect(limit).toBeGreaterThanOrEqual(50);
  });

  it("switching agents chains the new store's scan behind the running one", async () => {
    const searchSessions = vi.fn(
      async () => ({ rows: [] as SessionPickRow[], total: 0 }),
    );
    await mount(searchSessions);
    act(() => modeBtn("Fork").click());
    await settle();

    act(() => present(document.querySelector<HTMLButtonElement>(".form__agent-pick .dropdown__button"), "element \".form__agent-pick .dropdown__button\"").click());
    const codex = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
      (o) => o.textContent === "Codex",
    );
    act(() => present(codex, "codex").click());
    await act(async () => {});
    // The claude pass is still running and does not cover codex — the need
    // chains, it must not fire a concurrent second scan.
    expect(scan).toHaveBeenCalledTimes(1);

    await act(async () => finishScan());
    await act(async () => {});
    expect(scan).toHaveBeenCalledTimes(2);
    const [sources] = present(scan.mock.calls[1], "the second scan");
    expect(sources.map((s) => s.agentId)).toEqual(["codex"]);
  });
});
