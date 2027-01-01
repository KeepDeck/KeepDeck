// @vitest-environment happy-dom
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { ResumeCandidate } from "../../ipc/generated/lifecycle/ResumeCandidate";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AgentDialog } from "./AgentDialog";
import type { ModelPickDeps } from "./useModelPick";
import { ROLE_WORDS, roleChoiceView } from "../../presentation/roleChoiceView";
import { forkPickLine } from "../../presentation/sessionResumeView";
import type { SessionPreset } from "../../presentation/sessionPickView";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import type { OpenRole } from "../../ipc/generated/roles/OpenRole";

/** What the catalog says a team holding a lead alone is open to. */
const LED: OpenRole[] = [
  { role: "impl", address: "impl-1" },
  { role: "reviewer", address: "reviewer-1" },
  { role: "tester", address: "tester-1" },
  { role: "analyst", address: "analyst-1" },
];
import type { AgentDialogResult, AgentDialogTarget, PathProbe } from "../../domain/agents";
import { roleById } from "../../domain/mail";
import { NO_AGENT_MESSAGE } from "../../domain/deck";
import { present } from "@keepdeck/plugin-api/testing";

/** An agent that offers no list of models: the dialog shows no field of one. */
const NO_MODELS: ModelPickDeps = { lastModels: {}, askModels: async () => ({ kind: "notOffered" }) };

// The same seams the main suite pins: the worktree ipc behind the resume
// gate, the index manager behind the runtime, and one agent in the catalog
// that can start, resume and fork — so a target that HIDES continuations is
// hiding something the agent offers.
const worktreeIpc = vi.hoisted(() => ({
  probeWorktree: vi.fn((_path: string) =>
    Promise.resolve({ exists: true, isWorktree: false, branch: null }),
  ),
}));
vi.mock("../../ipc/worktree", () => worktreeIpc);
const WORKSPACE = { id: "ws-1", instance: createWorkspaceInstance() };
vi.mock("../../ipc/lifecycle", () => ({
  resumeOffers: async (_ws: string, _team: string, rows: ResumeCandidate[]) =>
    rows.map(({ read }) => read.dirPresent ? null : "dir-gone"),
}));
const sessionIndex = vi.hoisted(() => {
  const snapshot = { scanning: false, revision: 0 };
  return {
    ensureFresh: vi.fn(),
    snapshot: () => snapshot,
    subscribe: () => () => {},
  };
});
vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({
    sessionIndex,
    directoryProbe: worktreeIpc,
  }));
const CLAUDE = {
  id: "claude",
  label: "Claude Code",
  command: "claude",
  features: [
    { id: "session.new", label: "New sessions" },
    { id: "session.resume", label: "Resume" },
    { id: "session.fork", label: "Fork" },
    { id: "session.history", label: "History" },
  ],
  installed: true,
  path: null,
};
// The catalog the dialog reads — one agent, unless a test empties it.
const catalog = vi.hoisted(() => ({ agents: [] as unknown[], loading: false }));
vi.mock("../../app/useAgents", () => ({
  useAgents: () => catalog,
  resetAgentsCache: () => {},
}));

const MISSING: PathProbe = { exists: false, isWorktree: false, empty: false, branch: null };

const setValue = present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "input value property descriptor").set, "input value setter");

const member = (cwd: string | null = "/repo/wt"): AgentDialogTarget => ({
  kind: "member",
  teamId: "team-1",
  teamName: "api",
  cwd,
});

describe("AgentDialog targets", () => {
  let root: Root;
  let confirmed: AgentDialogResult[];

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "element \"host\""));
    confirmed = [];
    catalog.agents = [CLAUDE];
    catalog.loading = false;
    defaultAgentType = "claude";
  });
  afterEach(() => act(() => root.unmount()));
  let defaultAgentType: AgentDialogResult["agentType"];

  const mount = (
    target: AgentDialogTarget,
    repo: { cwd: string; branch: string | null } | null,
    open: readonly OpenRole[] = shipped.openToNew,
    preset?: SessionPreset,
    role?: string,
  ) =>
    act(async () =>
      root.render(
        createElement(AgentDialog, {
          workspace: WORKSPACE, journal: {},
          target,
          ...(preset && { preset }),
          ...(role !== undefined && { role }),
          roles: roleChoiceView(open, shipped.roles),
          defaultAgentType,
          remoteEnabled: false,
          defaultYolo: false,
          repo,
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

  const text = () => document.body.textContent ?? "";
  const byLabel = (label: string) =>
    document.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`);
  const submit = () =>
    act(() => {
      present(document
        .querySelector("form"), "element \"form\"")
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
  const type = (el: HTMLInputElement, value: string) =>
    act(() => {
      setValue.call(el, value);
      el.dispatchEvent(new Event("input", { bubbles: true }));
    });
  const rolePicker = () =>
    document.querySelector<HTMLButtonElement>(".form__role-pick .dropdown__button");
  const pickRole = (label: string) => {
    act(() => present(rolePicker(), "role picker").click());
    const option = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find(
      (button) => button.textContent === label,
    );
    if (!option) throw new Error(`no role option "${label}"`);
    act(() => option.click());
  };
  const roleAddress = () => document.querySelector(".form__role-address")?.textContent ?? null;
  const createBtn = () => present(document.querySelector<HTMLButtonElement>(".form__create"), "element \".form__create\"");

  it("a new team is a name and a directory — no agent, so none of the agent's questions", async () => {
    await mount({ kind: "new-team", suggestedName: "Team 3" }, { cwd: "/repo", branch: "main" });
    expect(text()).toContain("New team");
    expect(present(byLabel("Team name"), "Team name field").value).toBe("Team 3");
    expect(byLabel("Worktree path")).not.toBeNull();
    expect(byLabel("Agent name")).toBeNull();
    expect(text()).not.toContain("Start from");
    expect(text()).not.toContain("YOLO");
    expect(rolePicker()).toBeNull();
    expect(createBtn().textContent).toBe("Create team");

    type(present(byLabel("Team name"), "Team name field"), "  docs ");
    submit();
    expect(confirmed[0]).toMatchObject({ teamName: "docs", location: { kind: "main" } });
    expect("role" in confirmed[0]).toBe(false);
  });

  it("a new team needs no agent: with none installed it is still made, naming none", async () => {
    catalog.agents = [];
    defaultAgentType = null;
    await mount({ kind: "new-team", suggestedName: "Team 3" }, null);
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed[0]).toMatchObject({ agentType: null, teamName: "Team 3" });
  });

  it("a member with no agent installed says so in place of the list, and cannot be added", async () => {
    catalog.agents = [];
    defaultAgentType = null;
    await mount(member(), null, LED);
    pickRole(present(roleById("impl"), "roleById \"impl\"").label);
    expect(text()).toContain(NO_AGENT_MESSAGE);
    expect(document.querySelector(".form__agent-pick")).toBeNull();
    expect(createBtn().disabled).toBe(true);
    submit();
    expect(confirmed).toEqual([]);
  });

  it("a member asked for while the catalog loads waits for it, then takes the first agent", async () => {
    catalog.agents = [];
    catalog.loading = true;
    defaultAgentType = null;
    await mount(member(), null, LED);
    pickRole(present(roleById("impl"), "roleById \"impl\"").label);
    expect(text()).toContain("Looking for installed agents…");
    expect(createBtn().disabled).toBe(true);

    catalog.agents = [CLAUDE];
    catalog.loading = false;
    await mount(member(), null, LED);
    expect(document.querySelector(".form__agent-pick")).not.toBeNull();
    expect(createBtn().disabled).toBe(false);
    submit();
    expect(confirmed[0]).toMatchObject({ agentType: "claude", role: "impl" });
  });

  it("a cleared team name falls back to the suggestion rather than an empty team", async () => {
    await mount({ kind: "new-team", suggestedName: "Team 3" }, null);
    type(present(byLabel("Team name"), "Team name field"), "   ");
    submit();
    expect(confirmed[0].teamName).toBe("Team 3");
  });

  const roleOptions = () => {
    act(() => present(rolePicker(), "role picker").click());
    const labels = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].map((b) => b.textContent);
    act(() => present(rolePicker(), "role picker").click());
    return labels;
  };

  it("a member joins the team named in the title, picks a role, and chooses no location", async () => {
    await mount(member(), null, LED);
    expect(text()).toContain("New member of “api”");
    expect(byLabel("Team name")).toBeNull();
    expect(byLabel("Worktree path")).toBeNull();
    // Nothing is picked for the person: no address, and nothing to add yet.
    expect(present(rolePicker(), "role picker").textContent).toContain(ROLE_WORDS.prompt);
    expect(roleAddress()).toBeNull();
    expect(createBtn().disabled).toBe(true);
    pickRole(present(roleById("impl"), "roleById \"impl\"").label);
    // The address is minted free of what the roster holds, said as what it
    // is — a bare "impl-1" beside "Implementer" read as a duplicate.
    expect(text()).toContain("Teammates write to impl-1");
    // A continuation is on offer — the team's directory is there.
    expect(text()).toContain("Start from");
    expect(createBtn().textContent).toBe("Add member");
    submit();
    expect(confirmed[0]).toMatchObject({ role: "impl" });
    expect("teamName" in confirmed[0]).toBe(false);
  });

  it("offers the roles the catalog says the team is open to, each at the address the catalog gives", async () => {
    await mount(member(), null, [{ role: "impl", address: "impl-2" }]);
    expect(roleOptions()).toEqual([ROLE_WORDS.prompt, present(roleById("impl"), "roleById \"impl\"").label]);
    pickRole(present(roleById("impl"), "roleById \"impl\"").label);
    expect(roleAddress()).toBe("impl-2");
    expect(createBtn().disabled).toBe(false);
  });

  it("keeps the role on offer for a continuation — a resumed member is a member", async () => {
    await mount(member(), null, LED);
    const resume = present([...document.querySelectorAll<HTMLButtonElement>(".form__type")].find(
      (button) => button.textContent === "Resume",
    ), "agent type button \"Resume\"");
    await act(async () => resume.click());
    pickRole(present(roleById("impl"), "roleById \"impl\"").label);
    expect(roleAddress()).toBe("impl-1");
  });

  it("offers a team with nobody on it what the catalog says one takes, and picks neither", async () => {
    await mount(member(), null, shipped.openToNew);
    expect(roleOptions()).toEqual([ROLE_WORDS.prompt, present(roleById("lead"), "roleById \"lead\"").label, present(roleById("peer"), "roleById \"peer\"").label]);
    expect(roleAddress()).toBeNull();
    pickRole(present(roleById("peer"), "roleById \"peer\"").label);
    expect(roleAddress()).toBe("peer-1");
  });

  it("opens on a card's own session, picked to fork — and still asks for the role", async () => {
    const handle = { agent: "claude" as const, sessionId: "s-9", cwd: "/repo/wt", title: "auth bug" };
    await mount(member(), null, LED, { mode: "fork", handle, ranYolo: false });
    expect(text()).toContain(forkPickLine(handle));
    expect(createBtn().disabled).toBe(true);
    pickRole(present(roleById("impl"), "roleById \"impl\"").label);
    submit();
    expect(confirmed[0]).toMatchObject({ role: "impl", session: { mode: "fork", handle } });
  });

  it("opens on a session and role picked in the empty team's list — an agent with no YOLO shows no toggle and sends it off, however the session ran", async () => {
    const handle = { agent: "claude" as const, sessionId: "s-9", cwd: "/elsewhere", title: "auth bug" };
    await mount(member(), null, shipped.openToNew, { mode: "fork", handle, ranYolo: true }, "peer");
    expect(roleAddress()).toBe("peer-1");
    expect(document.querySelector(".form__yolo")).toBeNull();
    submit();
    expect(confirmed).toMatchObject([{ role: "peer", yolo: false, session: { mode: "fork", handle } }]);
  });

  it("keeps a session's own agent, pick and role while its CLI is gone or cannot fork — it says so, starts nothing, and forks once it can", async () => {
    const codex = { ...CLAUDE, id: "codex", label: "Codex" };
    const handle = { agent: "codex" as const, sessionId: "s-9", cwd: "/elsewhere", title: "auth bug" };
    const open = () => mount(member(), null, shipped.openToNew, { mode: "fork", handle, ranYolo: true }, "peer");
    const agentField = () => present(document.querySelector(".form__agent-pick .dropdown__button"), "the Agent field").textContent;
    defaultAgentType = "codex";
    catalog.agents = [CLAUDE, codex];
    await open();
    expect(createBtn().disabled).toBe(false);

    catalog.agents = [CLAUDE];
    await open();
    expect(agentField()).toContain("codex");
    expect(document.querySelector(".form__error")?.textContent).toContain("“codex” is not available");
    expect(createBtn().textContent).toBe("Fork session");
    expect(createBtn().disabled).toBe(true);
    submit();
    expect(confirmed).toEqual([]);

    // There, but its plugin no longer forks: no fresh start in its place.
    catalog.agents = [CLAUDE, { ...codex, features: codex.features.filter(({ id }) => id !== "session.fork") }];
    await open();
    expect(document.querySelector(".form__error")?.textContent).toBe("Codex cannot fork a session");
    expect(createBtn().textContent).toBe("Fork session");
    submit();
    expect(confirmed).toEqual([]);

    catalog.agents = [CLAUDE, codex];
    await open();
    expect(document.querySelector(".form__error")).toBeNull();
    submit();
    expect(confirmed).toMatchObject([{ agentType: "codex", role: "peer", session: { mode: "fork", handle } }]);
  });

  it("forks a session of an agent that can only fork, beside one that starts fresh", async () => {
    const forker = { ...CLAUDE, id: "forker", label: "Forker", features: [{ id: "session.fork", label: "Fork" }] };
    const handle = { agent: "forker" as const, sessionId: "s-9", cwd: "/elsewhere", title: "auth bug" };
    defaultAgentType = "forker";
    catalog.agents = [CLAUDE, forker];
    await mount(member(), null, shipped.openToNew, { mode: "fork", handle, ranYolo: undefined }, "peer");
    submit();
    expect(confirmed).toMatchObject([{ agentType: "forker", session: { mode: "fork", handle } }]);
  });

  describe("opened to resume a session that ran in YOLO", () => {
    const handle = { agent: "claude" as const, sessionId: "s-9", cwd: "/repo/wt", title: "auth bug" };
    // Nothing is listed: the pick is off the page.
    const open = async () => {
      catalog.agents = [{ ...CLAUDE, features: [...CLAUDE.features, { id: "execution.yolo", label: "YOLO" }] }, { ...CLAUDE, id: "codex", label: "Codex" }];
      await mount(member(), null, shipped.openToNew, { mode: "resume", handle, ranYolo: true }, "lead");
    };
    const toggle = () => present(document.querySelector<HTMLInputElement>(".form__yolo input"), "the YOLO toggle");

    it("shows the toggle on with session and role picked, and resumes as it stands or as the person flips it", async () => {
      await open();
      expect(toggle().checked).toBe(true);
      expect(text()).toContain("Resumes in /repo/wt");
      expect(createBtn().textContent).toBe("Resume session");
      expect(confirmed).toEqual([]);
      submit();
      act(() => toggle().click());
      submit();
      expect(confirmed).toMatchObject([
        { role: "lead", yolo: true, session: { mode: "resume", handle } },
        { role: "lead", yolo: false, session: { mode: "resume", handle } },
      ]);
    });

    it("holds back when its folder is gone, or its CLI is, and then claims no resume", async () => {
      worktreeIpc.probeWorktree.mockResolvedValueOnce({ exists: false, isWorktree: false, branch: null });
      await open();
      expect(document.querySelector(".form__error")?.textContent).toContain("directory is gone");
      submit();

      act(() => root.unmount());
      root = createRoot(present(document.getElementById("host"), "element \"host\""));
      await open();
      catalog.agents = catalog.agents.slice(1);
      await mount(member(), null, shipped.openToNew, { mode: "resume", handle, ranYolo: true }, "lead");
      expect(document.querySelector(".form__error")?.textContent).toContain("“claude” is not available");
      expect(text()).not.toContain("Resumes in");
      submit();
      expect(confirmed).toEqual([]);
    });
  });

  it("offers no continuation while the team's directory is still being created", async () => {
    // Nothing to resume in, nothing to fork into — fresh only, until the
    // create lands.
    await mount(member(null), null, shipped.openToNew);
    expect(text()).not.toContain("Start from");
    expect(createBtn().textContent).toBe("Add member");
  });
});
