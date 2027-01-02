// @vitest-environment happy-dom
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { ResumeCandidate } from "../../ipc/generated/lifecycle/ResumeCandidate";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AgentDialog, type AgentDialogProps } from "./AgentDialog";
import type { IntentOutcome } from "../../domain/lifecycle";
import type { FolderUsage } from "../../ipc/generated/lifecycle/FolderUsage";
import { PLACE_WORDS, type NewTeamAsk } from "../../presentation/newTeamPlace";
import type { PlaceReads } from "./useNewTeamPlace";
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
import type { AgentDialogTarget } from "../../domain/agents";
import type { AgentDialogResult } from "../../presentation/agentDialog";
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

const NEW_TEAM = { kind: "new-team" as const, suggestedName: "Team 3" };
const KERNEL = { id: "kernel", path: "/work/kernel" };
const K0 = { id: "k0", path: "/work/k0" };
const form = (folders: NewTeamAsk["folders"], over: Partial<NewTeamAsk> = {}): NewTeamAsk =>
  ({ folders, sending: false, refusal: null, revision: 0, ...over });
/** Two repositories, each with a worktree and a free place of its own. */
const REPOS: PlaceReads = {
  inspect: async (path) => ({ isRepo: true, branch: path === KERNEL.path ? "mainline" : "main" }),
  trees: async (path) => [{ path: `${path}-uart`, registration: { checkout: "1:3", admin: "1:4" }, branch: "uart", head: null, detached: false, locked: false, prunable: false, changed: 0 }],
  branches: async () => ["main", "mainline", "stable"],
  holders: async () => ({ words: null, available: true }),
  place: async (folderId, candidate) => ({
    place: candidate ?? { path: `/work/kd-${folderId}-1`, branch: `kd/${folderId}/1` },
    held: null,
    source: { instance: "i", folderId, checkout: `${folderId}-checkout` },
  }),
  directory: async () => ({ kind: "usageUnknown", users: [] }),
};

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
    reads = REPOS;
    folderRemoval = null;
  });
  let reads: PlaceReads;
  let folderRemoval: AgentDialogProps["folderRemoval"];
  afterEach(() => act(() => root.unmount()));
  let defaultAgentType: AgentDialogResult["agentType"];

  const mount = (
    target: AgentDialogTarget,
    newTeam: NewTeamAsk | null,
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
          newTeam,
          placeReads: reads,
          pickFolder: async () => null,
          folderRemoval,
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
    await mount(NEW_TEAM, form([KERNEL]));
    expect(text()).toContain("New team");
    expect(present(byLabel("Team name"), "Team name field").value).toBe("Team 3");
    expect(text()).toContain(KERNEL.path);
    expect(byLabel("Agent name")).toBeNull();
    expect(text()).not.toContain("Start from");
    expect(text()).not.toContain("YOLO");
    expect(rolePicker()).toBeNull();
    expect(createBtn().textContent).toBe("Create team");

    type(present(byLabel("Team name"), "Team name field"), "  docs ");
    submit();
    expect(confirmed[0]).toMatchObject({ teamName: "docs", location: { kind: "main", folderId: "kernel" } });
    expect("role" in confirmed[0]).toBe(false);
  });

  it("a new team needs no agent: with none installed it is still made, naming none", async () => {
    catalog.agents = [];
    defaultAgentType = null;
    await mount(NEW_TEAM, form([KERNEL]));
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

  it("asks for a name again once it is cleared", async () => {
    await mount(NEW_TEAM, form([KERNEL]));
    type(present(byLabel("Team name"), "Team name field"), "   ");
    expect(createBtn().disabled).toBe(true);
    submit();
    expect(confirmed).toEqual([]);
  });

  describe("the place of a new team", () => {
    const button = (label: string) =>
      present([...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label), label);
    const press = (label: string) => act(async () => button(label).click());
    /** The row of the directory at `path`. */
    const row = (path: string) =>
      present([...document.querySelectorAll<HTMLButtonElement>(".team-place__row--choice")]
        .find((b) => b.querySelector(".team-place__where-path")?.textContent === path), path);
    const pick = (path: string) => act(async () => row(path).click());
    const pickRepository = async (folder: string) => {
      act(() => present(document.querySelector<HTMLButtonElement>(".team-place__folder .dropdown__button"), "repository picker").click());
      const option = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) => b.textContent?.includes(folder));
      await act(async () => present(option, folder).click());
    };
    const value = (label: string) => present(byLabel(label), label).value;
    /** `reads`, with every answer of the kernel's repository held back, and
     * each round of them let go by itself. */
    const heldKernel = () => {
      const rounds: (() => void)[] = [];
      const held = <T,>(answer: Promise<T>) => new Promise<T>((resolve) => rounds.push(() => void answer.then(resolve)));
      return {
        rounds,
        reads: {
          ...REPOS,
          trees: (path) => path === KERNEL.path ? held(REPOS.trees(path)) : REPOS.trees(path),
          place: (id, at) => id === "kernel" ? held(REPOS.place(id, at)) : REPOS.place(id, at),
        } satisfies PlaceReads,
      };
    };

    it("waits for a folder of several, and sends the picked one's place with its own source", async () => {
      await mount(NEW_TEAM, form([KERNEL, K0]));
      expect(createBtn().disabled).toBe(true);
      await pick(K0.path);
      await press(PLACE_WORDS.createWorktree);
      type(present(byLabel(PLACE_WORDS.base), "base"), "stable");
      submit();
      expect(confirmed[0]?.location).toEqual({
        kind: "new", path: "/work/kd-k0-1", branch: "kd/k0/1", baseBranch: "stable",
        source: { instance: "i", folderId: "k0", checkout: "k0-checkout" },
      });
    });

    it("drops the kernel's late place once k0 is the repository, and waits for a new one back on the kernel", async () => {
      const kernel = heldKernel();
      reads = kernel.reads;
      await mount(NEW_TEAM, form([KERNEL, K0]));
      type(present(byLabel("Team name"), "name"), "handoff");
      await press(PLACE_WORDS.createWorktree);
      // Of two repositories none is taken for the person.
      expect(byLabel(PLACE_WORDS.path)).toBeNull();
      await pickRepository("kernel");
      const first = kernel.rounds.splice(0);
      await pickRepository("k0");
      await act(async () => first.forEach((release) => release()));
      expect(value(PLACE_WORDS.path)).toBe("/work/kd-k0-1");
      submit();
      expect(confirmed[0]).toMatchObject({ teamName: "handoff", location: { path: "/work/kd-k0-1", source: { folderId: "k0" } } });

      await pickRepository("kernel");
      expect(value(PLACE_WORDS.path)).toBe("");
      expect(createBtn().disabled).toBe(true);
      type(present(byLabel(PLACE_WORDS.path), "path"), "/work/mine");
      await act(async () => kernel.rounds.forEach((release) => release()));
      expect(value(PLACE_WORDS.path)).toBe("/work/mine");
      expect(value(PLACE_WORDS.branch)).toBe("mine");
    });

    it("takes no repository for the person because it was read first", async () => {
      for (const late of [K0, KERNEL]) {
        for (const from of ["k0", null]) {
          let release = () => {};
          const held = new Promise<void>((resolve) => { release = resolve; });
          const asked: string[] = [];
          reads = {
            ...REPOS,
            inspect: async (path) => {
              if (path === late.path) await held;
              return REPOS.inspect(path);
            },
            place: (id, at) => {
              asked.push(id);
              return REPOS.place(id, at);
            },
          };
          act(() => root.render(null));
          await mount(NEW_TEAM, form([KERNEL, K0], from === null ? {} : { start: { folderId: from, tree: null } }));
          await press(PLACE_WORDS.createWorktree);
          // Only k0 itself, asked from and read, is offered a place.
          const shown = () => byLabel(PLACE_WORDS.path)?.value;
          expect(shown()).toBe(from !== null && late !== K0 ? "/work/kd-k0-1" : undefined);
          expect(createBtn().disabled).toBe(from === null || late === K0);
          await act(async () => release());
          expect(shown()).toBe(from === null ? undefined : "/work/kd-k0-1");
          if (from === null) {
            expect(createBtn().disabled).toBe(true);
            await pickRepository("k0");
          }
          expect(asked).toEqual(["k0"]);
          confirmed = [];
          submit();
          expect(confirmed[0]?.location).toMatchObject({ kind: "new", source: { folderId: "k0" } });
        }
      }
    });

    it("keeps the repository the person selected, and its branch, when another is read later", async () => {
      let release = () => {};
      const held = new Promise<void>((resolve) => { release = resolve; });
      reads = { ...REPOS, inspect: async (path) => {
        if (path === K0.path) await held;
        return REPOS.inspect(path);
      } };
      await mount(NEW_TEAM, form([KERNEL, K0]));
      await press(PLACE_WORDS.createWorktree);
      await pickRepository("kernel");
      type(present(byLabel(PLACE_WORDS.branch), "branch"), "docs/api");
      await act(async () => release());
      await vi.waitFor(() => expect(createBtn().disabled).toBe(false));
      submit();
      expect(confirmed[0]?.location).toMatchObject({ kind: "new", branch: "docs/api", source: { folderId: "kernel" } });
    });

    it("takes a folder out by its cross, asking first, and keeps the name and any other choice", async () => {
      const detached: string[] = [];
      let folders = [KERNEL, K0];
      const project = () => ({ ...WORKSPACE, name: "Devices", folders, worktreeBaseDir: null, panes: [] });
      // The deck says the folder is gone before the lifecycle answers.
      let answer = () => {};
      const show = () => {
        folderRemoval = {
          project: project(),
          folderUsage: async (): Promise<FolderUsage> => ({ kind: "free" }),
          onDetachFolder: (_ws, id) => new Promise<IntentOutcome>((resolve) => {
            detached.push(id);
            folders = folders.filter((folder) => folder.id !== id);
            answer = () => resolve({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } });
          }),
        };
        return mount(NEW_TEAM, form(folders));
      };
      const cross = (path: string) =>
        present(document.querySelector<HTMLButtonElement>(`.ui-remove[aria-label="Remove folder… (${path})"]`), path);
      const ask = (path: string) => act(async () => cross(path).click());
      const remove = async (path: string) => {
        await ask(path);
        await press("Remove folder");
        await show();
        await act(async () => answer());
      };

      await show();
      type(present(byLabel("Team name"), "name"), "docs");
      await pick(K0.path);

      // Asking picks nothing, sends nothing; cancelling leaves it all.
      await ask(KERNEL.path);
      // The form has a Cancel of its own.
      await act(async () => present(document.querySelector<HTMLButtonElement>(".workspaces__folder-dialog .form__cancel"), "the question's Cancel").click());
      expect(row(K0.path).getAttribute("aria-pressed")).toBe("true");
      expect(document.activeElement).toBe(cross(KERNEL.path));
      expect([confirmed, detached]).toEqual([[], []]);

      // A neighbour goes: the choice and the name stay.
      await remove(KERNEL.path);
      expect(row(K0.path).getAttribute("aria-pressed")).toBe("true");
      expect(value("Team name")).toBe("docs");
      expect(createBtn().disabled).toBe(false);

      // The picked one, which is the last: nothing is left to send.
      await remove(K0.path);
      expect(detached).toEqual(["kernel", "k0"]);
      expect(text()).toContain(PLACE_WORDS.noFolders);
      expect(value("Team name")).toBe("docs");
      expect(createBtn().disabled).toBe(true);
      expect(document.activeElement).toBe(button(PLACE_WORDS.chooseFolder));
    });

    it("keeps what was filled in through a refusal, and reads the place again", async () => {
      let asked = 0;
      reads = { ...REPOS, place: async (id, at) => {
        const answer = await REPOS.place(id, at);
        return { ...answer, source: answer.source && { ...answer.source, checkout: `read-${++asked}` } };
      } };
      await mount(NEW_TEAM, form([KERNEL]));
      type(present(byLabel("Team name"), "name"), "docs");
      await press(PLACE_WORDS.createWorktree);
      type(present(byLabel(PLACE_WORDS.branch), "branch"), "docs/api");
      await mount(NEW_TEAM, form([KERNEL], { sending: true }));
      expect(createBtn().disabled).toBe(true);
      await mount(NEW_TEAM, form([KERNEL], { refusal: "Not now.", revision: 1 }));
      expect(text()).toContain("Not now.");
      expect(value("Team name")).toBe("docs");
      expect(value(PLACE_WORDS.branch)).toBe("docs/api");
      await vi.waitFor(() => expect(createBtn().disabled).toBe(false));
      submit();
      expect(confirmed[0]?.location).toMatchObject({ branch: "docs/api", source: { checkout: `read-${asked}` } });
    });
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
