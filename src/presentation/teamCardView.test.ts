import { describe, expect, it } from "vitest";
import { MAX_PANES, TEAM_FULL_MESSAGE, teamHeldPath, type GitPosition, type Team, type Workspace } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { teamActsIn } from "../domain/deck/reducer.testSupport";
import type { TeamShape } from "../ipc/generated/arrangement/TeamShape";
import { SHAPE_WORDS } from "./arrangementWords";
import { teamCardsViewOn, teamHead, TEAM_CARD_WORDS } from "./teamCardView";
import { heldAt } from "./tasks/published.test-support";
import { present } from "@keepdeck/plugin-api/testing";

const attached: Team = {
  id: "team-1",
  name: "api",
  location: { kind: "attached", cwd: "/repo/.wt/api", branch: "kd/api" },
};
const creating: Team = {
  id: "team-2",
  name: "web",
  location: {
    kind: "provisioning",
    intent: { repo: "/repo", path: "/repo/.wt/web", branch: "kd/web", index: 2 },
  },
};
const failed: Team = {
  ...creating,
  id: "team-3",
  name: "docs",
  location:
    creating.location?.kind === "provisioning"
      ? { ...creating.location, error: "branch exists" }
      : creating.location,
};

const ws = (teams: Team[], members: Record<string, number>): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "web",
  cwd: "/repo",
  worktreeBaseDir: "/repo/.wt",
  teams,
  panes: teams.flatMap((team) =>
    Array.from({ length: members[team.id] ?? 0 }, (_, index) => ({
      id: `${team.id}-p${index + 1}`,
      agentType: "claude",
      team: { roleId: null, teamId: team.id, role: `impl-${index + 1}` },
    })),
  ),
});

const working: PaneActivity = { state: "working", since: 1 };
const waiting: PaneActivity = { state: "waiting", since: 2, reason: "permission" };
const done: PaneActivity = { state: "done", at: 3, interrupted: false };
const crashed: PaneActivity = { state: "failed", at: 4, error: "rate_limit" };


/** One card through the public door: the team's members take `activities`
 * in deck order, and the head, when given, sits at the team's directory. */
function card(
  deck: Workspace,
  team: Team,
  activities: (PaneActivity | undefined)[],
  head?: GitPosition,
) {
  const members = deck.panes.filter((pane) => pane.team.teamId === team.id);
  const live = new Map<string, PaneActivity>();
  members.forEach((pane, i) => {
    const activity = activities[i];
    if (activity) live.set(pane.id, activity);
  });
  const heads = new Map(head ? [[teamHeldPath(team), head]] : []);
  return present(teamCardsViewOn(deck, live, heads, null, acts(deck), unheard, unnamed).find((c) => c.id === team.id), `the ${team.id} card`);
}

/** The orchestrator's answer for `deck`, as a card is handed it. */
const acts = (deck: Workspace) => (teamId: string) => teamActsIn([deck])(deck.id, teamId);
/** No team's shape heard yet. */
const unheard = () => null;
/** No pane with a name to give. */
const unnamed = () => null;
const actionsOf = (view: { menu: readonly { action: string }[] }) => view.menu.map((item) => item.action);

describe("teamCardView", () => {
  it("is seven things: dot, name, menu, branch, size, directory, tasks — and nothing about the members", () => {
    const view = card(ws([attached], { "team-1": 3 }), attached, [working, done, undefined]);
    expect(view).toEqual({
      id: "team-1",
      name: "api",
      branch: "kd/api",
      cwd: "/repo/.wt/api",
      dir: "api",
      size: 3,
      dot: "working",
      tasksLine: null,
      className: "team-card team-card--working",
      menu: expect.any(Array),
    });
  });

  it("wears its dot's tone and, while its directory is not there, the pending rim", () => {
    expect(card(ws([creating], { "team-2": 1 }), creating, [undefined]).className).toBe(
      "team-card team-card--creating team-card--pending",
    );
  });

  it("prefers the live head's branch over the one on record, and has none for a bare directory", () => {
    const deck = ws([attached], { "team-1": 1 });
    expect(card(deck, attached, [], { branch: "kd/api-v2", head: "abc" }).branch).toBe(
      "kd/api-v2",
    );
    // A detached head names no branch; the record still does.
    expect(card(deck, attached, [], { head: "abc" }).branch).toBe("kd/api");
    const root: Team = { id: "team-9", name: "root", location: { kind: "attached", cwd: "/repo" } };
    expect(card(ws([root], {}), root, []).branch).toBeNull();
  });

  it("shows a team whose directory is on its way as pending, at the path it is heading for", () => {
    const view = card(ws([creating], { "team-2": 1 }), creating, [undefined]);
    expect(view).toMatchObject({
      branch: "kd/web",
      cwd: "/repo/.wt/web",
      dot: "creating",
    });
    expect(actionsOf(view)).toEqual(["add-member", "rename", "resume", "suspend", "disband", "even-grid", "lead-others", "undo"]);
  });

  it("offers Retry — in the menu, and only — once the create failed", () => {
    const view = card(ws([failed], { "team-3": 1 }), failed, [undefined]);
    expect(view.dot).toBe("failed");
    expect(view.className).toContain("team-card--pending");
    expect(actionsOf(view)).toEqual(["add-member", "rename", "resume", "suspend", "disband", "retry", "even-grid", "lead-others", "undo"]);
    // The error's words are not the card's: nothing here carries them.
    expect(JSON.stringify(view)).not.toContain("branch exists");
  });

  it("folds the members' activity to one dot on the pane ladder, with the team's own rungs in it", () => {
    const deck = ws([attached, failed], { "team-1": 2, "team-3": 1 });
    // Louder member wins; a finished turn is the quietest thing said.
    expect(card(deck, attached, [done, working]).dot).toBe("working");
    expect(card(deck, attached, [done]).dot).toBe("done");
    expect(card(deck, attached, []).dot).toBe("none");
    expect(card(deck, attached, [working, waiting]).dot).toBe("waiting");
    expect(card(deck, attached, [waiting, crashed]).dot).toBe("failed");
    // A member needing the person outranks a directory that is not there;
    // a failed create outranks any quieter member.
    expect(card(deck, failed, [waiting]).dot).toBe("waiting");
    expect(card(deck, failed, [working]).dot).toBe("failed");
  });

  it("counts a team of one exactly like a team of many", () => {
    const deck = ws([attached], { "team-1": 1 });
    const one = card(deck, attached, [working]);
    const many = card(ws([attached], { "team-1": 4 }), attached, [working]);
    expect({ ...one, size: 0 }).toEqual({ ...many, size: 0 });
    expect(one.size).toBe(1);
    expect(many.size).toBe(4);
  });
});

describe("TEAM_CARD_WORDS", () => {
  it("counts agents in words, one and many told apart, none said as such", () => {
    expect(TEAM_CARD_WORDS.agents(0)).toBe("No agents");
    expect(TEAM_CARD_WORDS.agents(1)).toBe("1 agent");
    expect(TEAM_CARD_WORDS.agents(3)).toBe("3 agents");
  });

  it("names the card and its menu after the team, and says every dot and action", () => {
    expect(TEAM_CARD_WORDS.card("api")).toBe("Team api");
    expect(TEAM_CARD_WORDS.dot.failed).toBe("Needs attention");
  });
});

describe("teamCardsViewOn and teamHead", () => {
  it("builds every card in deck order, each with its own head, its dot and its tasks line from the counts the board publishes", () => {
    const deck = ws([attached, creating], { "team-1": 2, "team-2": 0 });
    const heads = new Map([["/repo/.wt/api", { branch: "kd/api-live", head: "abc" }]]);
    // Life 2 at 13: one task to do on each of the two teams' boards.
    const { board } = heldAt(2, 13);
    const cards = teamCardsViewOn(deck, new Map([["team-1-p1", working]]), heads, board, acts(deck), unheard, unnamed);
    expect(cards.map((c) => [c.id, c.branch, c.dot, c.tasksLine])).toEqual([
      ["team-1", "kd/api-live", "working", "1 open"],
      ["team-2", "kd/web", "creating", "1 open"],
    ]);
    // A team the board holds no task of says nothing; nor does a board not held.
    const { board: alone } = heldAt(1, 9);
    expect(teamCardsViewOn(deck, new Map(), new Map(), alone, acts(deck), unheard, unnamed).map((c) => c.tasksLine)).toEqual(["2 open", null]);
    expect(teamCardsViewOn(deck, new Map(), new Map(), null, acts(deck), unheard, unnamed).map((c) => c.tasksLine)).toEqual([null, null]);
  });

  it("reads a team's head at its own directory", () => {
    const heads = new Map([
      ["/repo/.wt/api", { branch: "kd/api", head: "a" }],
      ["/repo", { branch: "main", head: "b" }],
    ]);
    expect(teamHead(attached, heads)?.branch).toBe("kd/api");
  });
});

describe("a card's menu", () => {
  it("is the team's one line-set, refusals and all — a full team refuses a member in the cap's words", () => {
    const full = ws([attached], { "team-1": MAX_PANES });
    const view = card(full, attached, []);
    expect(view.menu.find((item) => item.action === "add-member")?.refusal).toBe(TEAM_FULL_MESSAGE);
    // Its members are running: Suspend takes them, Resume has nobody.
    expect(view.menu.find((item) => item.action === "suspend")?.refusal).toBeNull();
    expect(view.menu.find((item) => item.action === "resume")?.refusal).toBe("No agent on this team is stopped.");
  });

  it("offers each team's shape after its acts, as the arrangement says it of that team, naming its lead", () => {
    const deck = ws([attached, creating], { "team-1": 2, "team-2": 1 });
    const shapes: Record<string, TeamShape> = {
      "team-1": {
        team: "team-1",
        custom: true,
        places: ["team-1-p1", "team-1-p2"],
        lead: "team-1-p1",
        offers: { even: { kind: "open" }, leadOthers: { kind: "open" }, undo: { kind: "open" } },
        undo: { kind: "leadOthers", lead: "team-1-p1" },
      },
    };
    const cards = teamCardsViewOn(
      deck,
      new Map(),
      new Map(),
      null,
      acts(deck),
      (teamId) => shapes[teamId] ?? null,
      (paneId) => (paneId === "team-1-p1" ? "Claude 1" : null),
    );
    const shaped = (menu: (typeof cards)[number]["menu"]) => menu.slice(-3).map(({ action, label, refusal, separatorBefore }) => [action, label, refusal, separatorBefore]);
    expect(shaped(cards[0].menu)).toEqual([
      ["even-grid", "Even grid", null, true],
      ["lead-others", "Claude 1 + others", null, false],
      ["undo", "Undo Claude 1 + others", null, false],
    ]);
    // The other team's shape is not heard yet.
    expect(shaped(cards[1].menu)).toEqual([
      ["even-grid", "Even grid", SHAPE_WORDS.notReady, true],
      ["lead-others", "Lead + others", SHAPE_WORDS.notReady, false],
      ["undo", "Undo", SHAPE_WORDS.notReady, false],
    ]);
  });

  it("is empty for a team the orchestrator no longer holds", () => {
    const deck = ws([attached], { "team-1": 1 });
    expect(teamCardsViewOn(deck, new Map(), new Map(), null, () => null, unheard, unnamed)[0].menu).toEqual([]);
  });
});
