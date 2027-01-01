// FIRST, before anything that reaches the mocked IPC: the doubles register
// when this module evaluates, and `../coreCommands` pulls the real
// `ipc/worktree` in if it gets there first.
import {
  PERSON,
  repoMode,
  resetCoreCommandTestState,
  setup,
  workspace,
} from "./testSupport";
import { beforeEach, describe, expect, it } from "vitest";
import type { CommandSource } from "../../domain/commands";
import type { Workspace } from "../../domain/deck";
import type { SpawnRefusal } from "../../ipc/generated/roles/SpawnRefusal";
import { intentOutcomeText } from "../../presentation/lifecycleWords";
import { spawnRefusalWords } from "../../presentation/rosterWords";
import { recordOf } from "../../testing/values.test-support";

beforeEach(() => {
  resetCoreCommandTestState();
});

/** A workspace with one team on a worktree of its own, one member on it. */
const teamed = (over: Partial<Workspace> = {}): Workspace =>
  workspace({
    teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }],
    panes: [{ id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
    ...over,
  });

const value = (result: { ok: boolean; value?: unknown }) => recordOf(result.value, "record");
const message = (result: { ok: boolean; error?: { message: string } }) => result.error?.message ?? "";

/** A call from the agent in `p1`, the lead of `team-1`. */
const FROM_LEAD: CommandSource = { kind: "external", client: "mcp", pane: { id: "p1", workspaceId: "ws-1", label: "Claude" } };

describe("who may start an agent", () => {
  it("is the catalog's to judge, asked by the seat of the agent calling — for a new team, onto none", async () => {
    const { registry, judgeSpawn, createTeam } = setup([teamed()]);
    const made = await registry.execute("team.create", { workspace: "web", agentType: "claude", model: "cli-default", directory: "/elsewhere", role: "lead" }, FROM_LEAD);
    expect(made.ok).toBe(true);
    expect(judgeSpawn).toHaveBeenLastCalledWith({ kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-1" }, null, [], "lead");
    expect(createTeam).toHaveBeenCalledOnce();
  });

  it("asks it of a plugin as the person, who acts through it", async () => {
    const { registry, judgeSpawn } = setup([teamed()]);
    await registry.execute("team.add", { workspace: "web", agentType: "claude", team: "team-1", role: "impl-1" }, PERSON);
    // The team's seats as they stand: the judge reads the role asked as the
    // team's admission does.
    expect(judgeSpawn).toHaveBeenCalledExactlyOnceWith({ kind: "user" }, "team-1", [{ address: "lead", roleId: null }], "impl-1");
  });

  it("says the judge's refusal in its words, and lands no team", async () => {
    const { registry, judgeSpawn, createTeam, deck } = setup([teamed()]);
    const refusal: SpawnRefusal = { kind: "power", refusal: { kind: "mayNot", power: "manageAgents" } };
    judgeSpawn.mockResolvedValueOnce(refusal);
    const made = await registry.execute("team.create", { workspace: "web", agentType: "claude", model: "cli-default", directory: "/elsewhere", role: "lead" }, FROM_LEAD);
    expect(made.ok).toBe(false);
    expect(message(made)).toBe(spawnRefusalWords(refusal));
    expect(createTeam).not.toHaveBeenCalled();
    expect(deck.workspaces[0].teams).toHaveLength(1);
  });

  it("starts nothing for an outside call no pane on the deck holds, and asks nobody", async () => {
    const { registry, judgeSpawn, createTeam, createPane } = setup([teamed()]);
    const gone: CommandSource = { kind: "external", client: "mcp", pane: { id: "p9", workspaceId: "ws-1", label: "Claude" } };
    const made = await registry.execute("team.create", { workspace: "web", agentType: "claude", model: "cli-default", directory: "/elsewhere", role: "lead" }, gone);
    const added = await registry.execute("team.add", { workspace: "web", agentType: "claude", model: "cli-default", team: "team-1", role: "impl-1" }, gone);
    for (const result of [made, added]) {
      expect(result.ok).toBe(false);
      expect(message(result)).toContain("only an agent pane can manage agents");
    }
    expect(judgeSpawn).not.toHaveBeenCalled();
    expect(createTeam).not.toHaveBeenCalled();
    expect(createPane).not.toHaveBeenCalled();
  });
});

describe("team.create", () => {
  it("is born with its first agent and its directory — a new worktree in a repo workspace, the agent under the role it asked for", async () => {
    repoMode.isRepo = true;
    const { registry, deck, createTeam } = setup([workspace({ worktreeBaseDir: "/wt" })]);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "api", role: "lead", paneName: "planner" },
      PERSON,
    );
    expect(result.ok).toBe(true);
    const ws = deck.workspaces[0];
    const [member] = ws.panes;
    expect(value(result)).toMatchObject({
      teamId: "team-1",
      workspaceId: "ws-1",
      name: "api",
      paneId: member.id,
      // The worktree ahead is the team's, and the answer says so.
      worktree: { path: "/wt/kd-web-1", branch: "kd/web/1" },
    });
    // The same door "+ Team" goes through, with the first member riding
    // along: the team lands with it seated, or not at all. The place is
    // the machine's next free one.
    expect(createTeam).toHaveBeenCalledExactlyOnceWith({
      workspace: { id: "ws-1", instance: ws.instance },
      name: "api",
      site: { kind: "new", place: null, base: null },
      member: { pane: expect.objectContaining({ name: "planner" }), role: "lead", asker: "user" },
    });
    expect(ws.panes).toHaveLength(1);
    expect(member).toMatchObject({ name: "planner", team: { teamId: "team-1", role: "lead" } });
  });

  it("asks for the first agent's role, and lands no team without one", async () => {
    // An agent never makes an empty team; the person's "+ Team" door is
    // the one way to one.
    const { registry, deck, createTeam } = setup([workspace({})]);
    const result = await registry.execute("team.create", { workspace: "web", agentType: "claude", directory: "root" }, PERSON);
    expect(result.ok).toBe(false);
    expect(createTeam).not.toHaveBeenCalled();
    expect(deck.workspaces[0].teams ?? []).toEqual([]);
  });

  it("lands nothing when its first agent cannot be seated", async () => {
    const { registry, deck, roster } = setup([workspace({})]);
    roster.admit.mockReturnValueOnce({ kind: "refused", refusal: { why: { kind: "unknown" }, address: "wizard", open: [] } });
    const result = await registry.execute("team.create", { workspace: "web", agentType: "claude", directory: "root", role: "wizard" }, PERSON);
    expect(result.ok).toBe(false);
    expect(deck.workspaces[0].teams ?? []).toEqual([]);
    expect(deck.workspaces[0].panes).toEqual([]);
  });

  it("runs in the workspace root, or in an existing directory, when told to — under an auto name when none is given", async () => {
    const { registry, deck } = setup([workspace({})]);
    const root = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", directory: "root", role: "lead" },
      PERSON,
    );
    expect(root.ok).toBe(true);
    expect(value(root)).toMatchObject({ teamId: "team-1", name: "Team 1", worktree: null });
    expect(deck.workspaces[0].teams?.[0]).toMatchObject({
      name: "Team 1",
      location: { kind: "attached", cwd: "/repo" },
    });

    const elsewhere = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "docs", directory: "/elsewhere/docs", role: "peer" },
      PERSON,
    );
    expect(elsewhere.ok).toBe(true);
    expect(deck.workspaces[0].teams?.[1].location).toEqual({ kind: "attached", cwd: "/elsewhere/docs" });
    expect(deck.workspaces[0].panes.map((pane) => pane.team.teamId)).toEqual(["team-1", "team-2"]);
  });

  it("runs in the workspace root where no new worktree can be made, as the dialog's defaults do", async () => {
    const { registry, deck } = setup([workspace({ worktreeBaseDir: null })]);
    const result = await registry.execute("team.create", { workspace: "web", agentType: "claude", name: "api", role: "lead" }, PERSON);
    expect(result.ok).toBe(true);
    expect(value(result)).toMatchObject({ name: "api", worktree: null });
    expect(deck.workspaces[0].teams?.[0].location).toEqual({ kind: "attached", cwd: "/repo" });
  });

  it("refuses the root by its holder's name when a team already works there and no folder was named", async () => {
    // The fallback never shares quietly: a team at the root still refuses
    // it, unless the agent says it means to share.
    const { registry, createTeam } = setup([workspace({ worktreeBaseDir: null, teams: [{ id: "team-1", name: "main", location: { kind: "attached", cwd: "/repo" } }] })]);
    const result = await registry.execute("team.create", { workspace: "web", agentType: "claude", name: "second", role: "lead" }, PERSON);
    expect(result.ok).toBe(false);
    expect(message(result)).toContain("shared: true");
    expect(createTeam).not.toHaveBeenCalled();
  });

  it("refuses a name a team here already holds, and sends the agent to no other team", async () => {
    // An agent puts members on its own team only: joining the holder of the
    // name is not a step it can take.
    const { registry } = setup([teamed()]);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: " API ", directory: "root", role: "lead" },
      PERSON,
    );
    expect(result.ok).toBe(false);
    expect(message(result)).toContain("name the new team otherwise");
    expect(message(result)).not.toContain("team.add");
  });

  it("refuses a directory a team here works in unasked — naming the team, and the way to mean it", async () => {
    const { registry, createTeam, previewTeamTarget } = setup([teamed()]);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "second", directory: "/wt/api/", role: "lead" },
      PERSON,
    );
    expect(result.ok).toBe(false);
    // The machine is asked about the folder as one spelling names it.
    expect(previewTeamTarget).toHaveBeenCalledWith(expect.anything(), "root", { kind: "directory", path: "/wt/api" });
    // The refusal names whose the directory is, and the flag for when the
    // agent means a second team there.
    expect(message(result)).toContain("team-1");
    expect(message(result)).toContain("shared: true");
    expect(createTeam).not.toHaveBeenCalled();
  });

  it("says the machine's refusal of a held place, which no flag can overrule", async () => {
    const { registry, createTeam } = setup([teamed()]);
    const held = { kind: "refused", refusal: { kind: "locationHeld" } } as const;
    createTeam.mockResolvedValueOnce(held);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "second", directory: "/wt/pending", shared: true, role: "lead" },
      PERSON,
    );
    expect(result.ok).toBe(false);
    expect(message(result)).toBe(intentOutcomeText(held));
  });

  it("names a holder abroad as such, and sends the agent to no team there", async () => {
    const { registry } = setup([
      workspace({}),
      workspace({ id: "ws-2", name: "site", teams: [{ id: "team-9", name: "api", location: { kind: "attached", cwd: "/wt/api" } }] }),
    ]);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "second", directory: "/wt/api", role: "lead" },
      PERSON,
    );
    expect(result.ok).toBe(false);
    expect(message(result)).toContain("workspace “site”");
    expect(message(result)).not.toContain("team.add");
    // It still says the way to mean it.
    expect(message(result)).toContain("shared: true");
  });

  it("makes the second team after the agent confirms the offered directory and its users", async () => {
    const { registry, deck } = setup([teamed()]);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "second", directory: "/wt/api/", shared: true, shareConfirmation: "test-share", role: "lead" },
      PERSON,
    );
    expect(result.ok).toBe(true);
    const teams = deck.workspaces[0].teams ?? [];
    expect(teams).toHaveLength(2);
    expect(teams.map((team) => team.name)).toEqual(["api", "second"]);
    expect(
      teams.every(
        (team) => team.location?.kind === "attached" && team.location.cwd.startsWith("/wt/api"),
      ),
    ).toBe(true);
  });

  it("refuses a directory another workspace's team holds, naming whose including the root", async () => {
    // team.add cannot reach a team in another workspace, so the refusal
    // says which workspace to go to instead of a bare "held".
    const { registry, deck } = setup([
      workspace({}),
      workspace({
        id: "ws-2",
        name: "site",
        teams: [{ id: "team-1", name: "shared", location: { kind: "attached", cwd: "/wt/shared" } }],
      }),
    ]);
    const abroad = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "mine", directory: "/wt/shared/", role: "lead" },
      PERSON,
    );
    expect(abroad.ok).toBe(false);
    expect(message(abroad)).toContain("shared");
    expect(message(abroad)).toContain("site");
    expect(deck.workspaces[0].teams ?? []).toEqual([]);

    // The same checkout is occupied across project boundaries.
    const rootThere = await registry.execute(
      "team.create",
      { workspace: "site", agentType: "claude", name: "root", directory: "root", role: "lead" },
      PERSON,
    );
    expect(rootThere.ok).toBe(true);
    const rootHere = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", name: "root", directory: "root", role: "lead" },
      PERSON,
    );
    expect(rootHere.ok).toBe(false);
    expect(message(rootHere)).toContain("site");
    expect(deck.workspaces[0].teams ?? []).toEqual([]);
  });

  it("says so when the workspace is gone by the time the team would be made", async () => {
    // The landing's own refusal, translated: a caller that got a teamId
    // for a team no workspace holds would go on addressing it.
    const { registry, createTeam } = setup([workspace({})]);
    const gone = { kind: "refused", refusal: { kind: "notFound" } } as const;
    createTeam.mockResolvedValueOnce(gone);
    const result = await registry.execute(
      "team.create",
      { workspace: "web", agentType: "claude", directory: "root", role: "lead" },
      PERSON,
    );
    expect(result.ok).toBe(false);
    expect(message(result)).toBe(intentOutcomeText(gone));
  });
});

describe("team.add", () => {
  it("puts a new agent on the team — by id or by name — under the role asked for", async () => {
    const { registry, deck } = setup([teamed()]);
    // "reviewer-1", not the first working role beside a lone lead: the role
    // ASKED for has to be the one that lands.
    const byId = await registry.execute(
      "team.add",
      { workspace: "web", team: "team-1", agentType: "codex", role: "reviewer-1" },
      PERSON,
    );
    expect(byId.ok).toBe(true);
    expect(value(byId)).toMatchObject({ teamId: "team-1" });
    const byName = await registry.execute(
      "team.add",
      { workspace: "web", agentType: "claude", team: " Api ", role: "impl-1" },
      PERSON,
    );
    expect(byName.ok).toBe(true);
    const members = deck.workspaces[0].panes.map((pane) => pane.team);
    expect(members[1]).toEqual({ teamId: "team-1", role: "reviewer-1", roleId: null });
    expect(members[2]).toEqual({ teamId: "team-1", role: "impl-1", roleId: null });
    expect(deck.workspaces[0].teams).toHaveLength(1);
  });

  it("refuses a team that is not here, and says the catalog's refusal of a role with what the team is open to", async () => {
    const { registry, roster } = setup([teamed()]);
    const missing = await registry.execute("team.add", { workspace: "web", agentType: "claude", team: "nope", role: "impl-1" }, PERSON);
    expect(missing.ok).toBe(false);
    expect(message(missing)).toContain('no team "nope"');
    roster.admit.mockReturnValueOnce({ kind: "refused", refusal: { why: { kind: "taken" }, address: "lead", open: [{ role: "impl", address: "impl-1" }] } });
    const taken = await registry.execute(
      "team.add",
      { workspace: "web", agentType: "claude", team: "team-1", role: "lead" },
      PERSON,
    );
    expect(roster.admit).toHaveBeenLastCalledWith([{ address: "lead", roleId: null }], ["lead"]);
    expect(taken.ok).toBe(false);
    expect(message(taken)).toContain('"lead" is taken on that team');
    expect(message(taken)).toContain("open to impl-1");
  });

  it("refuses a seventeenth member — sixteen on one team is the cap", async () => {
    const crowd = Array.from({ length: 16 }, (_, i) => ({
      id: `p${i}`,
      agentType: "claude" as const,
      team: { roleId: null, teamId: "team-1", role: i === 0 ? "lead" : `impl-${i}` },
    }));
    const { registry, deck } = setup([teamed({ panes: crowd })]);
    const result = await registry.execute("team.add", { workspace: "web", agentType: "claude", team: "team-1", role: "reviewer-1" }, PERSON);
    expect(result.ok).toBe(false);
    expect(message(result)).toContain("full");
    expect(deck.workspaces[0].panes).toHaveLength(16);
  });
  it("asks the catalog's judge onto the team it named, and an agent onto another team is refused before anything is asked of the machine", async () => {
    const { registry, deck, createPane, judgeSpawn } = setup([teamed()]);
    judgeSpawn.mockResolvedValueOnce({ kind: "otherTeam" });
    const refused = await registry.execute("team.add", { workspace: "web", agentType: "claude", model: "cli-default", team: "api", role: "impl-1" }, FROM_LEAD);
    expect(judgeSpawn).toHaveBeenCalledExactlyOnceWith({ kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-1" }, "team-1", [{ address: "lead", roleId: null }], "impl-1");
    expect(refused.ok).toBe(false);
    expect(message(refused)).toBe(spawnRefusalWords({ kind: "otherTeam" }));
    expect(createPane).not.toHaveBeenCalled();
    expect(deck.workspaces[0].panes).toHaveLength(1);
  });

  it.each([
    { command: "team.create", args: { workspace: "web", directory: "/elsewhere", role: "lead" } },
    { command: "team.add", args: { workspace: "web", team: "team-1", role: "impl-1" } },
  ])("$command requires an agent type even when the workspace has a selectable agent", async ({ command, args }) => {
    const { registry, createPane, createTeam } = setup([teamed()]);
    expect(await registry.execute(command, args, PERSON)).toMatchObject({
      ok: false,
      error: { code: "invalid-args", message: 'missing required argument "agentType"' },
    });
    expect(await registry.execute(command, { ...args, agentType: "  " }, PERSON)).toMatchObject({
      ok: false,
      error: { message: 'argument "agentType" must not be blank' },
    });
    expect(createTeam).not.toHaveBeenCalled();
    expect(createPane).not.toHaveBeenCalled();
  });

  it("refuses an agent nobody named a role for — through either door, and adds nobody", async () => {
    const { registry, deck } = setup([teamed()]);
    const added = await registry.execute("team.add", { workspace: "web", agentType: "claude", team: "team-1" }, PERSON);
    expect(added.ok).toBe(false);
    expect(message(added)).toContain('"role"');
    const created = await registry.execute("team.create", { workspace: "web", agentType: "claude", directory: "/elsewhere" }, PERSON);
    expect(created.ok).toBe(false);
    expect(message(created)).toContain('"role"');
    expect(deck.workspaces[0].panes).toHaveLength(1);
  });
});
