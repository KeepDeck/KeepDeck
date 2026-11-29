import { describe, expect, expectTypeOf, it } from "vitest";
import { createWorkspaceInstance } from "../../workspaceInstance";
import { MAX_PANES } from "../layout";
import type { Pane } from "../panes/model";
import type { Workspace } from "../workspaces";
import { findTeam, findTeamInDeck, membersOf, teamIdsAreUnique, teamIdsOf } from "./collection";
import { teamHeldPath } from "./claims";
import {
  createTeam,
  dissolveTeam,
  joinTeam,
  landingTeamName,
  nextAutoTeamName,
  renameTeam,
  resolveTeamProvisioning,
  setTeamProvisioningError,
  settleRoster,
  teamNameTaken,
} from "./lifecycle";
import { createFailed, createIsOut } from "./placement";
import type { Team, TeamLocation } from "./model";
import { present } from "@keepdeck/plugin-api/testing";

/** The workspace's root team, in its own folder: where a pane runs until it
 * joins another. */
const ROOT: Team = { id: "team-r", name: "root", location: { kind: "attached", cwd: "/ws-1" } };
/** Agent `id` on ROOT, under its own id. */
const pane = (id: string): Pane => ({ id, agentType: "claude", team: { teamId: ROOT.id, role: id, roleId: null } });

describe("settleRoster", () => {
  const api: Team = { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } };
  const web: Team = { id: "team-2", name: "web", location: { kind: "attached", cwd: "/wt/web" } };
  const on = (id: string, teamId: string, role: string): Pane => ({
    id,
    agentType: "claude",
    team: { teamId, role, roleId: null },
  });
  const deck = (): Workspace[] => [
    {
      id: "ws-1",
      instance: createWorkspaceInstance(),
      name: "ws-1",
      cwd: "/ws-1",
      worktreeBaseDir: null,
      teams: [api, web],
      panes: [on("p1", "team-1", "lead"), on("p2", "team-1", "impl-1"), on("p3", "team-2", "lead")],
    },
  ];
  const rolesOf = (list: Workspace[]) => list[0].panes.map((p) => `${p.id}=${p.team.role}`);

  it("writes the name and every role in one step — a swap never holds one address twice", () => {
    // p1 and p2 trade addresses. Done a pane at a time, either order passes
    // through a moment with two `lead`s or two `impl-1`s — the state every
    // roster rule exists to make unreachable.
    const next = settleRoster(deck(), "ws-1", "team-1", "platform", [
      { roleId: null, paneId: "p1", role: "impl-1" },
      { roleId: null, paneId: "p2", role: "lead" },
    ]);
    expect(findTeam(next[0], "team-1")).toEqual({ ...api, name: "platform" });
    expect(rolesOf(next)).toEqual(["p1=impl-1", "p2=lead", "p3=lead"]);
    // The ids and the directory are exactly what they were: a rename and a
    // re-role move nobody anywhere.
    expect(next[0].panes.map((p) => p.team.teamId)).toEqual(["team-1", "team-1", "team-2"]);
    expect(findTeam(next[0], "team-1")?.location).toBe(api.location);
  });

  it("renames without touching the panes, and re-roles without touching the name", () => {
    const start = deck();
    const renamed = settleRoster(start, "ws-1", "team-1", "  platform ", [
      { roleId: null, paneId: "p1", role: "lead" },
      { roleId: null, paneId: "p2", role: "impl-1" },
    ]);
    expect(findTeam(renamed[0], "team-1")?.name).toBe("platform");
    expect(renamed[0].panes[0]).toBe(start[0].panes[0]);
    expect(renamed[0].panes[1]).toBe(start[0].panes[1]);

    const reroled = settleRoster(start, "ws-1", "team-1", "api", [
      { roleId: null, paneId: "p1", role: "lead" },
      { roleId: null, paneId: "p2", role: "impl-2" },
    ]);
    expect(findTeam(reroled[0], "team-1")).toBe(api);
    expect(rolesOf(reroled)).toEqual(["p1=lead", "p2=impl-2", "p3=lead"]);
  });

  it("refuses, with the same array, anything that is not a roster edit of this team", () => {
    const start = deck();
    const both = [
      { roleId: null, paneId: "p1", role: "lead" },
      { roleId: null, paneId: "p2", role: "impl-1" },
    ];
    const refused: [string, Workspace[]][] = [
      ["gone team", settleRoster(start, "ws-1", "team-9", "api", [])],
      ["blank name", settleRoster(start, "ws-1", "team-1", "  ", both)],
      ["another team's name", settleRoster(start, "ws-1", "team-1", " WEB ", both)],
      ["a member left out", settleRoster(start, "ws-1", "team-1", "api", [both[0]])],
      [
        "another team's pane",
        settleRoster(start, "ws-1", "team-1", "api", [both[0], { roleId: null, paneId: "p3", role: "impl-1" }]),
      ],
      [
        "a pane that is not here",
        settleRoster(start, "ws-1", "team-1", "api", [both[0], { roleId: null, paneId: "p9", role: "impl-1" }]),
      ],
      [
        "a pane listed twice",
        settleRoster(start, "ws-1", "team-1", "api", [both[0], { roleId: null, paneId: "p1", role: "impl-1" }]),
      ],
      ["a blank role", settleRoster(start, "ws-1", "team-1", "api", [both[0], { roleId: null, paneId: "p2", role: " " }])],
    ];
    for (const [why, result] of refused) expect(result, why).toBe(start);
  });

  it("writes the role a place names beside its address, a change of that alone being a change", () => {
    // The head of another role keeps the head's address: only the role
    // beside it moves, and it has to land.
    const start = deck();
    const chief = settleRoster(start, "ws-1", "team-1", "api", [
      { roleId: "chief", paneId: "p1", role: "lead" },
      { roleId: null, paneId: "p2", role: "impl-1" },
    ]);
    expect(chief[0].panes[0].team).toEqual({ teamId: "team-1", role: "lead", roleId: "chief" });
    expect(chief[0].panes[1]).toBe(start[0].panes[1]);
    const back = settleRoster(chief, "ws-1", "team-1", "api", [
      { roleId: null, paneId: "p1", role: "lead" },
      { roleId: null, paneId: "p2", role: "impl-1" },
    ]);
    expect(back[0].panes[0].team).toEqual({ teamId: "team-1", role: "lead", roleId: null });
  });

  it("answers the same array when nothing changes", () => {
    const start = deck();
    expect(
      settleRoster(start, "ws-1", "team-1", "api", [
        { roleId: null, paneId: "p1", role: "lead" },
        { roleId: null, paneId: "p2", role: "impl-1" },
      ]),
    ).toBe(start);
  });
});

const workspace = (id: string, panes: Pane[], teams?: Team[]): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name: id,
  cwd: `/${id}`,
  worktreeBaseDir: null,
  panes,
  ...(teams && { teams }),
});

const attached = (cwd: string): TeamLocation => ({ kind: "attached", cwd });
const creating = (path: string): TeamLocation => ({
  kind: "provisioning",
  intent: { repo: "/ws-1", path, index: 1 },
});

describe("TeamLocation", () => {
  it("names a directory or a create — never the root, never a remote", () => {
    // A team runs somewhere; the root is a directory like any other it can
    // be attached to, and a remote endpoint is the pane's own affair.
    const ok: TeamLocation[] = [attached("/wt/1"), creating("/wt/2")];
    expect(ok).toHaveLength(2);
    expectTypeOf<"main">().not.toExtend<TeamLocation["kind"]>();
    expectTypeOf<"remote">().not.toExtend<TeamLocation["kind"]>();
  });
});

describe("createTeam", () => {
  const spec = (over: Partial<Team> = {}): Team & { location: TeamLocation } => ({
    id: "team-1",
    name: "api",
    location: attached("/wt/1"),
    ...over,
  });

  it("adds a team that owns a directory", () => {
    const next = createTeam([workspace("ws-1", [])], "ws-1", spec());
    expect(next[0].teams).toEqual([spec()]);
  });

  it("can attach a team to the workspace root — it is a directory like any other", () => {
    const next = createTeam([workspace("ws-1", [])], "ws-1", spec({ location: attached("/ws-1") }));
    expect(teamHeldPath(present(next[0].teams, "the created team's list")[0])).toBe("/ws-1");
  });

  it("refuses a name some team holds, a blank name and a used id", () => {
    const base = createTeam([workspace("ws-1", [])], "ws-1", spec());
    expect(createTeam(base, "ws-1", spec({ id: "team-2", name: " API " }))).toBe(base);
    expect(createTeam(base, "ws-1", spec({ id: "team-2", name: "  " }))).toBe(base);
    expect(createTeam(base, "ws-1", spec({ name: "web" }))).toBe(base);
    expect(teamNameTaken(base[0], "Api")).toBe(true);
    expect(teamNameTaken(base[0], "Api", "team-1")).toBe(false);
  });

  it("writes a team into a directory another team works in — who holds a folder is not its to judge", () => {
    // The lifecycle machine refuses a held place before the deck ever sees
    // the team; a second judge here would refuse what the machine allowed.
    const base = createTeam([workspace("ws-1", [])], "ws-1", spec());
    const second = createTeam(base, "ws-1", spec({ id: "team-2", name: "web", location: attached("/wt/1/") }));
    expect(second[0].teams?.map((team) => team.id)).toEqual(["team-1", "team-2"]);
    // Both work in the one directory, spelled as each asked for it.
    expect(second[0].teams?.map((team) => teamHeldPath(team))).toEqual(["/wt/1", "/wt/1/"]);
  });
});

describe("provisioning on the team", () => {
  const card = () =>
    createTeam([workspace("ws-1", [])], "ws-1", {
      id: "team-1",
      name: "api",
      location: creating("/wt/1"),
    });

  it("resolves a create into the directory it landed at", () => {
    const next = resolveTeamProvisioning(card(), "ws-1", "team-1", { cwd: "/wt/1", branch: "b" });
    expect(findTeam(next[0], "team-1")?.location).toEqual({ kind: "attached", cwd: "/wt/1", branch: "b" });
    expect(resolveTeamProvisioning(next, "ws-1", "team-1", { cwd: "/x", branch: "y" })).toBe(next);
  });

  it("records and clears the failure, keeping the intent for Retry", () => {
    const failed = setTeamProvisioningError(card(), "ws-1", "team-1", "boom");
    const failedTeam = present(findTeam(failed[0], "team-1"), "the team-1 card");
    const location = present(failedTeam.location, "the failed team's location");
    expect(location.kind === "provisioning" && location.error).toBe("boom");
    expect(setTeamProvisioningError(failed, "ws-1", "team-1", "boom")).toBe(failed);
    const retried = setTeamProvisioningError(failed, "ws-1", "team-1", null);
    expect(present(findTeam(retried[0], "team-1"), "the retried team-1 card").location).toEqual(creating("/wt/1"));
  });

  it("answers the two questions a card holds — still out, or failed — and never both", () => {
    // The card's rim, the roster's status word, the retry door and the
    // retry tool all ask these here; a fold spelled at each of them is how
    // the next state a card can hold would move one and not the rest.
    const out = present(findTeam(card()[0], "team-1"), "the team-1 card").location;
    expect(createIsOut(out)).toBe(true);
    expect(createFailed(out)).toBe(false);
    const failed = present(
      findTeam(setTeamProvisioningError(card(), "ws-1", "team-1", "boom")[0], "team-1"),
      "the failed team-1 card",
    ).location;
    expect(createIsOut(failed)).toBe(false);
    expect(createFailed(failed)).toBe(true);
    // A team that runs, or one with no directory yet, is neither.
    expect(createIsOut({ kind: "attached", cwd: "/wt/1" })).toBe(false);
    expect(createFailed({ kind: "attached", cwd: "/wt/1" })).toBe(false);
    expect(createFailed(undefined)).toBe(false);
  });
});

describe("renameTeam", () => {
  const base = () =>
    createTeam([workspace("ws-1", [pane("pane-1")], [ROOT])], "ws-1", {
      id: "team-3",
      name: "api",
      location: attached("/wt/3"),
    });

  it("renames the team and leaves the panes alone", () => {
    const on = joinTeam(base(), "ws-1", "pane-1", "team-3", "lead", null);
    const renamed = renameTeam(on, "ws-1", "team-3", "platform");
    expect(findTeam(renamed[0], "team-3")?.name).toBe("platform");
    expect(renamed[0].panes[0]).toBe(on[0].panes[0]);
  });

  it("reverts an empty name to the auto name, and refuses a taken one", () => {
    let list = createTeam(base(), "ws-1", { id: "team-4", name: "web", location: attached("/wt/4") });
    // The auto name is read from the names the workspace holds, never from
    // the id — an id is a random token. Two other teams here, the root and
    // web: "Team 3".
    expect(findTeam(renameTeam(list, "ws-1", "team-3", "  ")[0], "team-3")?.name).toBe("Team 3");
    expect(renameTeam(list, "ws-1", "team-3", "WEB")).toBe(list);
    // Re-spelling its own name is a rename, not a collision.
    list = renameTeam(list, "ws-1", "team-3", "API");
    expect(findTeam(list[0], "team-3")?.name).toBe("API");
  });
});

describe("joinTeam", () => {
  const base = () =>
    createTeam([workspace("ws-1", [pane("pane-1"), pane("pane-2")], [ROOT])], "ws-1", {
      id: "team-1",
      name: "api",
      location: attached("/wt/1"),
    });

  it("puts a pane on the team under the role it is given", () => {
    const on = joinTeam(base(), "ws-1", "pane-1", "team-1", "lead", null);
    expect(on[0].panes[0].team).toEqual({ teamId: "team-1", role: "lead", roleId: null });
    expect(joinTeam(on, "ws-1", "pane-1", "team-1", "impl-1", null)[0].panes[0].team.role).toBe("impl-1");
    // The role beside the address lands with it, and a change of it alone
    // is a change.
    const chief = joinTeam(on, "ws-1", "pane-1", "team-1", "lead", "chief");
    expect(chief[0].panes[0].team).toEqual({ teamId: "team-1", role: "lead", roleId: "chief" });
    expect(joinTeam(chief, "ws-1", "pane-1", "team-1", "lead", "chief")).toBe(chief);
  });

  it("refuses a blank role and a gone team", () => {
    const on = joinTeam(base(), "ws-1", "pane-1", "team-1", "lead", null);
    expect(joinTeam(on, "ws-1", "pane-2", "team-1", " ", null)).toBe(on);
    expect(joinTeam(on, "ws-1", "pane-2", "team-9", "impl-1", null)).toBe(on);
  });

  it("caps a team at MAX_PANES — the grid its panes lay out on", () => {
    const many = Array.from({ length: MAX_PANES + 1 }, (_, i) => pane(`pane-${i + 1}`));
    let list = createTeam([workspace("ws-1", many, [ROOT])], "ws-1", {
      id: "team-1",
      name: "api",
      location: attached("/wt/1"),
    });
    for (let i = 1; i <= MAX_PANES; i += 1) {
      list = joinTeam(list, "ws-1", `pane-${i}`, "team-1", `impl-${i}`, null);
    }
    expect(membersOf(list[0], "team-1")).toHaveLength(MAX_PANES);
    expect(joinTeam(list, "ws-1", `pane-${MAX_PANES + 1}`, "team-1", "extra", null)).toBe(list);
  });

  it("writes the membership by id, and the team keeps its directory whatever the roster does", () => {
    const on = joinTeam(base(), "ws-1", "pane-1", "team-1", "lead", null);
    expect(on[0].panes[0].team).toEqual({ teamId: "team-1", role: "lead", roleId: null });
    expect(findTeam(on[0], "team-1")?.location).toEqual(attached("/wt/1"));
  });
});

describe("dissolveTeam", () => {
  it("removes a team with nobody on it, and refuses one with members", () => {
    // A team is dissolved empty: its members come off it only by closing,
    // which is the close flow's, not a transform here.
    const base = createTeam([workspace("ws-1", [pane("pane-1")], [ROOT])], "ws-1", {
      id: "team-1",
      name: "api",
      location: attached("/wt/1"),
    });
    const on = joinTeam(base, "ws-1", "pane-1", "team-1", "lead", null);
    expect(dissolveTeam(on, "ws-1", "team-1")).toBe(on);
    expect(dissolveTeam(base, "ws-1", "team-1")[0].teams).toEqual([ROOT]);
    expect(dissolveTeam(base, "ws-1", "team-9")).toBe(base);
  });
});

describe("nextAutoTeamName and teamIdsOf", () => {
  const at = (cwd: string): TeamLocation => ({ kind: "attached", cwd });
  const ws = (id: string, teams: Team[]): Workspace => ({
    id,
    instance: createWorkspaceInstance(),
    name: id,
    cwd: "/repo",
    worktreeBaseDir: null,
    panes: [],
    teams,
  });

  it("counts on from the workspace's own teams, skipping a name some team holds — never reading an id", () => {
    expect(nextAutoTeamName(ws("ws-1", []))).toBe("Team 1");
    const two = ws("ws-1", [
      { id: "team-9f3a1c20", name: "api", location: at("/a") },
      { id: "team-1", name: "Team 3", location: at("/b") },
    ]);
    // Two teams → "Team 3", held → "Team 4".
    expect(nextAutoTeamName(two)).toBe("Team 4");
    // A team being renamed does not count against itself.
    expect(nextAutoTeamName(two, "team-1")).toBe("Team 2");
  });

  it("names a landing team as asked while the name is free, and by the next auto name once a team holds it", () => {
    const one = ws("ws-1", [{ id: "team-1", name: "api", location: at("/a") }]);
    expect(landingTeamName(one, " web ")).toBe("web");
    expect(landingTeamName(one, "api")).toBe("Team 2");
    expect(landingTeamName(one, "  ")).toBe("Team 2");
    expect(landingTeamName(one, undefined)).toBe("Team 2");
  });

  it("finds a team anywhere in the deck by id alone — never by name", () => {
    const deck = [ws("ws-1", [{ id: "team-1", name: "api", location: at("/a") }]), ws("ws-2", [{ id: "team-x", name: "web", location: at("/b") }])];
    const found = findTeamInDeck(deck, "team-x");
    expect(found?.workspace.id).toBe("ws-2");
    expect(found?.team.name).toBe("web");
    expect(findTeamInDeck(deck, "web")).toBeUndefined();
    expect(findTeamInDeck(deck, "team-9")).toBeUndefined();
  });

  it("tells a deck whose team ids repeat across workspaces from one whose do not", () => {
    const one = ws("ws-1", [{ id: "team-1", name: "a", location: at("/a") }]);
    expect(teamIdsAreUnique([one, ws("ws-2", [{ id: "team-2", name: "a", location: at("/b") }])])).toBe(true);
    expect(teamIdsAreUnique([one, ws("ws-2", [{ id: "team-1", name: "b", location: at("/b") }])])).toBe(false);
  });

  it("collects every team id across the deck — what a fresh id must not repeat", () => {
    const deck = [ws("ws-1", [{ id: "team-1", name: "a", location: at("/a") }]), ws("ws-2", [{ id: "team-x", name: "b", location: at("/b") }])];
    expect(teamIdsOf(deck)).toEqual(new Set(["team-1", "team-x"]));
    expect(teamIdsOf([ws("ws-3", [])])).toEqual(new Set());
  });
});
