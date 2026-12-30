// FIRST, before anything that reaches the mocked IPC: the doubles register
// when this module evaluates, and `../coreCommands` pulls the real
// `ipc/worktree` in if it gets there first.
import {
  AGENTS,
  PERSON,
  paneTerminals,
  repoMode,
  resetCoreCommandTestState,
  settingsState,
  setup,
  workspace,
} from "./testSupport";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  TEAM_FULL_MESSAGE,
  WORKSPACE_GONE_MESSAGE,
  paneProvisioning,
} from "../../domain/deck";
import type { CommandSource } from "../../domain/commands";
import type { ModelsAnswer } from "../../ipc/generated/model-catalog/ModelsAnswer";
import { intentOutcomeText } from "../../presentation/lifecycleWords";
import { deliverTask } from "./deliverTask";
import { workspaceArchivedMessage } from "./targets";
import { recordOf, stringOf } from "../../testing/values.test-support";

beforeEach(() => {
  resetCoreCommandTestState();
});
afterEach(() => {
  vi.useRealTimers();
});

/**
 * What every door that starts an agent shares — the agent and its mode, its
 * pane, the task, the landing and its refusals — asked here of
 * `team.create`, whose first agent goes through it as `team.add`'s does.
 */
describe("a new agent, as a door starts it", () => {
  it("starts a pane in a non-repo workspace, and selects nothing itself — the step that seats it lands it", async () => {
    const { registry, deck } = setup([workspace({})]);
    const result = await registry.execute(
      "team.create",
      { role: "lead", workspace: "web", agentType: "codex", paneName: "helper" },
      PERSON,
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const value = recordOf(result.value, "spawn result");
    expect(value.worktree).toBeNull();
    const ws = deck.workspaces[0];
    expect(ws.panes).toHaveLength(1);
    expect(ws.panes[0]).toMatchObject({ agentType: "codex", name: "helper" });
    expect(ws.panes[0].id).toBe(stringOf(value.paneId, "pane id"));
    expect(deck.selectWorkspace).not.toHaveBeenCalled();
  });

  it("says who asked for the agent it lands: the person for a plugin, the agent in the pane that called", async () => {
    const { registry, createTeam, createPane } = setup([
      workspace({
        teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }],
        panes: [{ id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
      }),
    ]);
    const lead: CommandSource = { kind: "external", client: "mcp", pane: { id: "p1", workspaceId: "ws-1", label: "Claude" } };
    const results = [
      await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude", directory: "/elsewhere" }, PERSON),
      await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude", model: "cli-default", directory: "/apart" }, lead),
      await registry.execute("team.add", { role: "impl-1", workspace: "web", agentType: "claude", team: "team-1" }, PERSON),
      await registry.execute("team.add", { role: "impl-2", workspace: "web", agentType: "claude", model: "cli-default", team: "team-1" }, lead),
    ];
    expect(results.map((result) => result.ok)).toEqual([true, true, true, true]);
    expect(createTeam.mock.calls.map(([request]) => request.member?.asker)).toEqual(["user", "agent"]);
    expect(createPane.mock.calls.map(([request]) => request.asker)).toEqual(["user", "agent"]);
  });

  it("asks for a new worktree at the machine's next free place in a repo workspace with a base dir", async () => {
    repoMode.isRepo = true;
    const { registry, deck, createTeam } = setup([
      workspace({ worktreeBaseDir: "/wt", panes: [{ id: "p0", agentType: "claude" }] }),
    ]);
    const result = await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude" }, PERSON);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(createTeam.mock.calls[0][0].site).toEqual({ kind: "new", place: null, base: null });
    const pane = deck.workspaces[0].panes[1];
    const card = paneProvisioning(deck.workspaces[0], pane);
    // The answer names the pane the machine made and the worktree ahead —
    // read off the pane as the deck holds it.
    expect(recordOf(result.value, "spawn result")).toMatchObject({
      paneId: pane.id,
      worktree: { path: card?.intent.path, branch: card?.intent.branch },
    });
  });

  it("asks for the root without a base folder, or outside a repository", async () => {
    repoMode.isRepo = true;
    const { registry, createTeam } = setup([workspace({ worktreeBaseDir: null })]);
    await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude" }, PERSON);
    expect(createTeam.mock.calls[0][0].site).toEqual({ kind: "root" });
  });

  it("says the catalog's refusal of a role it does not know, even for a team of its own", async () => {
    // A role is an address some roster reads, and "wizard" is one the
    // catalog accounts for nobody by.
    const { registry, deck, roster } = setup([workspace({})]);
    roster.admit.mockReturnValueOnce({ kind: "refused", refusal: { why: { kind: "unknown" }, address: "wizard", open: [] } });
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", role: "wizard" },
      PERSON,
    );
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toContain("wizard");
    expect(deck.workspaces[0].panes).toHaveLength(0);
  });

  it("reports a refusal instead of a paneId that was never added", async () => {
    // The landing's own refusals, which this command translates. Reporting a
    // paneId for a pane that is not in the deck is the failure this exists
    // to prevent.
    const { registry, createTeam } = setup([workspace({})]);

    createTeam.mockResolvedValueOnce({ kind: "refused", refusal: { kind: "rejected", why: { kind: "teamFull" } } });
    const full = await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude" }, PERSON);
    expect(full.ok).toBe(false);
    if (!full.ok) expect(full.error.message).toBe(TEAM_FULL_MESSAGE);

    const held = { kind: "refused", refusal: { kind: "locationHeld" } } as const;
    createTeam.mockResolvedValueOnce(held);
    const refused = await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude" }, PERSON);
    expect(refused.ok).toBe(false);
    if (!refused.ok) expect(refused.error.message).toBe(intentOutcomeText(held));
  });

  it("honors the global YOLO default, gated on the agent's support", async () => {
    settingsState.current = { defaultYolo: true };
    const { registry, deck } = setup([workspace({})]);

    await registry.execute(
      "team.create",
      { role: "lead", workspace: "web", agentType: "claude" },
      PERSON,
    );
    expect(deck.workspaces[0].panes[0].yolo).toBe(true);

    await registry.execute(
      "team.create",
      { role: "lead", workspace: "web", agentType: "codex", shared: true },
      PERSON,
    );
    // codex's fixture declares no support — the default must not leak, and
    // off never lands as an explicit false (sparse like every other surface).
    expect("yolo" in deck.workspaces[0].panes[1]).toBe(false);
  });

  it("refuses a blank workspace instead of starting one in the active one", async () => {
    // `workspace` is declared required, so reading it with the OPTIONAL
    // reader would turn a blank one into "omitted", which resolves to the
    // ACTIVE workspace — a pane started somewhere the caller never named,
    // reported as success.
    const { registry, deck, createTeam } = setup([workspace({})]);

    const blank = await registry.execute("team.create", { role: "lead", workspace: "  ", agentType: "claude" }, PERSON);

    expect(blank.ok).toBe(false);
    if (!blank.ok) expect(blank.error.message).toBe('argument "workspace" must not be blank');
    expect(createTeam).not.toHaveBeenCalled();
    expect(deck.selectWorkspace).not.toHaveBeenCalled();
  });

  it("refuses an unknown agent type", async () => {
    const { registry } = setup([workspace({})]);
    const result = await registry.execute(
      "team.create",
      { role: "lead", workspace: "web", agentType: "gemini" },
      PERSON,
    );
    expect(result).toEqual({
      ok: false,
      error: { code: "failed", message: 'unknown agent type "gemini"' },
    });
  });

  it("refuses an agent that does not support new sessions", async () => {
    const { registry } = setup([workspace({})]);
    const original = AGENTS[1].features;
    AGENTS[1].features = [
      { id: "session.history", label: "Session history" },
    ];
    try {
      const result = await registry.execute(
        "team.create",
        { role: "lead", workspace: "web", agentType: "codex" },
        PERSON,
      );
      expect(result).toEqual({
        ok: false,
        error: {
          code: "failed",
          message: 'agent type "codex" does not support new sessions',
        },
      });
    } finally {
      AGENTS[1].features = original;
    }
  });

  it("refuses when no agent is there to run, before anything lands — none is assumed", async () => {
    const { registry, deck, createTeam } = setup([workspace({ panes: [{ id: "p0", agentType: "claude" }] })]);
    const catalog = AGENTS.splice(0);
    try {
      const result = await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude" }, PERSON);
      expect(result).toEqual({
        ok: false,
        error: {
          code: "failed",
          message: 'unknown agent type "claude"',
        },
      });
    } finally {
      AGENTS.push(...catalog);
    }
    expect(createTeam).not.toHaveBeenCalled();
    expect(deck.workspaces[0].panes).toHaveLength(1);
  });

  it("refuses to start one in an archived workspace, and names it", async () => {
    const { registry, createTeam } = setup([
      workspace({ archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } }),
    ]);
    const result = await registry.execute("team.create", { role: "lead", workspace: "web", agentType: "claude" }, PERSON);
    expect(result).toEqual({ ok: false, error: { code: "failed", message: workspaceArchivedMessage({ name: "web" }) } });
    expect(createTeam).not.toHaveBeenCalled();
  });

  it("refuses one whose workspace was archived while it waited", async () => {
    let finishInspect!: (value: { isRepo: boolean; head: string; branch: string }) => void;
    repoMode.inspect = () =>
      new Promise((resolve) => {
        finishInspect = resolve;
      });
    // A base folder: the repo inspect is the await the archive lands across.
    const workspaces = [workspace({ worktreeBaseDir: "/wt" })];
    const { registry, createTeam } = setup(workspaces);

    const pending = registry.execute("team.create", { role: "lead", workspace: "web", agentType: "codex" }, PERSON);
    await vi.waitFor(() => expect(finishInspect).toBeTypeOf("function"));
    workspaces[0] = { ...workspaces[0], archived: { at: "2026-11-16T00:00:00.000Z", phase: "archiving" } };
    finishInspect({ isRepo: false, head: "abc", branch: "main" });

    await expect(pending).resolves.toEqual({
      ok: false,
      error: { code: "failed", message: workspaceArchivedMessage({ name: "web" }) },
    });
    expect(createTeam).not.toHaveBeenCalled();
  });

  it("does not land a delayed one on a replacement with the same id", async () => {
    let finishInspect!: (value: {
      isRepo: boolean;
      head: string;
      branch: string;
    }) => void;
    repoMode.inspect = () =>
      new Promise((resolve) => {
        finishInspect = resolve;
      });
    const workspaces = [workspace({ worktreeBaseDir: "/wt" })];
    const { registry, deck, createTeam } = setup(workspaces);

    const pending = registry.execute(
      "team.create",
      { role: "lead", workspace: "web", agentType: "codex" },
      PERSON,
    );
    await vi.waitFor(() => expect(finishInspect).toBeTypeOf("function"));
    const replacement = workspace({ name: "replacement", cwd: "/replacement" });
    workspaces.splice(0, 1, replacement);
    finishInspect({ isRepo: false, head: "abc", branch: "main" });

    await expect(pending).resolves.toEqual({
      ok: false,
      error: {
        code: "failed",
        message: WORKSPACE_GONE_MESSAGE,
      },
    });
    expect(replacement.panes).toEqual([]);
    // The pane is never even offered: the workspace the start began in is
    // gone, and the command notices before shaping anything for it.
    expect(createTeam).not.toHaveBeenCalled();
    expect(deck.selectWorkspace).not.toHaveBeenCalled();
  });

  it("delivers the task into the pane once its session is live", async () => {
    vi.useFakeTimers();
    const { registry, deck } = setup([workspace({})]);
    const result = await registry.execute(
      "team.create",
      { role: "lead", workspace: "web", agentType: "claude", task: "fix the header" },
      PERSON,
    );
    expect(result.ok).toBe(true);
    const paneId = deck.workspaces[0].panes[0].id;
    // Nothing goes before the pane's session is up.
    await vi.advanceTimersByTimeAsync(1_000);
    expect(paneTerminals.sent).toEqual([]);
    paneTerminals.sessions.set(paneId, 4);
    await vi.advanceTimersByTimeAsync(1_000);
    // The task text is PASTED, and its Enter asked of the terminal as its
    // own write after it — a CR inside the paste would be content, not Enter.
    expect(paneTerminals.sent).toEqual([{ session: 4, input: { kind: "paste", text: "fix the header", submit: true, by: "deck" } }]);
  });
});

describe("the model an agent is started on", () => {
  const LEAD: CommandSource = { kind: "external", client: "mcp", pane: { id: "p1", workspaceId: "ws-1", label: "Claude" } };
  const catalog = {
    models: [
      { id: "one", label: "One", version: "1.5", efforts: [{ id: "low", label: "Low" }, { id: "high", label: "High" }] },
      { id: "plain", label: "Plain\nmodel", efforts: [] },
    ],
  };
  const lacks = (gap: "model" | "effort"): ModelsAnswer => ({ kind: "ready", catalog, age: "fresh", gap });
  const onTeam = () =>
    setup([
      workspace({
        teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }],
        panes: [{ id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
      }),
    ]);
  const CREATE = { role: "lead", workspace: "web", agentType: "claude" };
  const ADD = { role: "impl-1", workspace: "web", agentType: "claude", team: "team-1" };

  it("is asked of the list where the agent will work, goes with it, and is repeated as asked for", async () => {
    const { registry, models, createPane, createTeam, deck } = onTeam();
    const place = { agent: "claude", workspace: { id: "ws-1", instance: deck.workspaces[0].instance } };
    const choice = { id: "one", effort: "high" };
    const added = await registry.execute("team.add", { ...ADD, model: "id:one", effort: "high" }, LEAD);
    expect(models.ask).toHaveBeenLastCalledWith({ ...place, cwd: "/wt/api" }, "settled", choice);
    expect(createPane.mock.calls[0][0].pane.modelChoice).toEqual(choice);
    expect(added).toMatchObject({ ok: true, value: { model: "id:one", effort: "high" } });

    for (const [directory, cwd] of [["/elsewhere", "/elsewhere"], ["root", "/repo"], [undefined, "/repo"]]) {
      const made = await registry.execute("team.create", { ...CREATE, ...(directory && { directory }), shared: true, model: "id:one" }, PERSON);
      expect(made).toMatchObject({ ok: true, value: { model: "id:one" } });
      expect(models.ask).toHaveBeenLastCalledWith({ ...place, cwd }, "settled", { id: "one" });
    }
    expect(createTeam.mock.calls[0][0].member?.pane.modelChoice).toEqual({ id: "one" });
  });

  it("is the CLI's own for an agent that says so and a plugin that says nothing, and no list is asked", async () => {
    const { registry, models, createPane } = onTeam();
    const results = [
      await registry.execute("team.add", { ...ADD, model: "cli-default" }, LEAD),
      await registry.execute("team.add", { ...ADD, role: "impl-2" }, PERSON),
    ];
    for (const result of results) expect(result).toMatchObject({ ok: true, value: { model: "cli-default" } });
    for (const [{ pane }] of createPane.mock.calls) expect(pane).not.toHaveProperty("modelChoice");
    expect(models.ask).not.toHaveBeenCalled();
  });

  it.each<[string, Record<string, string>, ModelsAnswer | null, string]>([
    ["none named", {}, null, "model-required: name the model"],
    ["another form", { model: "one" }, null, 'model-malformed: "one"'],
    ["an empty id", { model: "id: " }, null, "model-malformed: "],
    ["an effort with the CLI's own", { model: "cli-default", effort: "low" }, null, "effort-without-model: "],
    ["an effort alone", { effort: "low" }, null, "effort-without-model: "],
    ["no such model", { model: "id:two" }, lacks("model"), "model-unknown: claude offers no id:two here. It offers:\nid:one (One 1.5): low, high\nid:plain (Plain model)"],
    ["no such effort", { model: "id:one", effort: "max" }, lacks("effort"), 'effort-unknown: id:one has no effort "max". It has low, high'],
    ["an effort of a model without", { model: "id:plain", effort: "low" }, lacks("effort"), 'effort-unknown: id:plain has no effort "low". It has no efforts'],
    ["an agent without a list", { model: "id:one" }, { kind: "notOffered" }, "models-not-offered: "],
    ["a list not read", { model: "id:one" }, { kind: "failed" }, "models-failed: the models of claude could not be read in /wt/api. Check that the folder is there"],
  ])("is refused before anything lands: %s", async (_what, named, answer, said) => {
    const { registry, models, createPane, createTeam } = onTeam();
    if (answer) models.ask.mockResolvedValue(answer);
    for (const [command, args] of [["team.add", ADD], ["team.create", { ...CREATE, directory: "/wt/api" }]] as const) {
      const result = await registry.execute(command, { ...args, ...named }, LEAD);
      expect(result.ok ? "" : result.error.message, command).toContain(said);
    }
    expect(models.ask).toHaveBeenCalledTimes(answer ? 2 : 0);
    expect(createPane).not.toHaveBeenCalled();
    expect(createTeam).not.toHaveBeenCalled();
  });

  it("is checked for a plugin as for an agent", async () => {
    const { registry, models, createPane } = onTeam();
    models.ask.mockResolvedValue(lacks("model"));
    const result = await registry.execute("team.add", { ...ADD, model: "id:two" }, PERSON);
    expect(result.ok ? "" : result.error.message).toContain("model-unknown: ");
    expect(createPane).not.toHaveBeenCalled();
  });

  it("is waited for 20 seconds and no longer, and lands nothing once its list comes late", async () => {
    vi.useFakeTimers();
    const { registry, models, createPane } = onTeam();
    let read!: (answer: ModelsAnswer) => void;
    models.ask.mockReturnValue(new Promise((resolve) => (read = resolve)));
    let said: string | null = null;
    void registry.execute("team.add", { ...ADD, model: "id:one" }, LEAD).then((result) => (said = result.ok ? "" : result.error.message));
    await vi.advanceTimersByTimeAsync(19_999);
    expect(said).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(said).toContain("models-not-read-yet: ");
    read({ kind: "ready", catalog, age: "fresh", gap: null });
    await vi.advanceTimersByTimeAsync(1_000);
    expect(createPane).not.toHaveBeenCalled();
  });

  it("does not land in a workspace that went while its list was read", async () => {
    const { registry, models, createPane, deck } = onTeam();
    models.ask.mockImplementation(async () => {
      deck.workspaces.splice(0, 1);
      return { kind: "ready", catalog, age: "fresh", gap: null };
    });
    const result = await registry.execute("team.add", { ...ADD, model: "id:one" }, LEAD);
    expect(result).toMatchObject({ ok: false, error: { message: WORKSPACE_GONE_MESSAGE } });
    expect(createPane).not.toHaveBeenCalled();
  });

  it.each([["team.add", ADD], ["team.create", CREATE]] as const)("does not land by %s once whoever called was closed while its list was read", async (command, args) => {
    const { registry, models, createPane, createTeam, deck } = onTeam();
    models.ask.mockImplementation(async () => {
      deck.workspaces[0] = { ...deck.workspaces[0], panes: [] };
      return { kind: "ready", catalog, age: "fresh", gap: null };
    });
    expect(await registry.execute(command, { ...args, model: "id:one" }, LEAD)).toMatchObject({ ok: false });
    expect(models.ask).toHaveBeenCalledOnce();
    expect(createPane).not.toHaveBeenCalled();
    expect(createTeam).not.toHaveBeenCalled();
  });

  it("is asked of the folder its team got while the caller was judged", async () => {
    const { registry, models, judgeSpawn, deck } = onTeam();
    judgeSpawn.mockImplementationOnce(async () => {
      deck.workspaces[0] = { ...deck.workspaces[0], teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/new" } }] };
      return null;
    });
    await registry.execute("team.add", { ...ADD, model: "id:one" }, LEAD);
    expect(models.ask.mock.calls[0][0].cwd).toBe("/wt/new");
  });
});

describe("deliverTask", () => {
  it("gives up when the pane's session never comes up", async () => {
    const delivered = await deliverTask("ghost-pane", "task", async () => {});
    expect(delivered).toBe(false);
    expect(paneTerminals.sent).toEqual([]);
  });

  it("says whether the pane's terminal took it", async () => {
    paneTerminals.sessions.set("pane-1", 4);
    expect(await deliverTask("pane-1", "task", async () => {})).toBe(true);
    paneTerminals.took = "noTerminal";
    expect(await deliverTask("pane-1", "task", async () => {})).toBe(false);
  });
});
