import { describe, expect, it } from "vitest";
import { MAX_PANES, TEAM_FULL_MESSAGE, type Team, type TeamActs, type Project } from "../domain/deck";
import type { TeamGates } from "../domain/lifecycle";
import { createProjectInstance } from "../domain/projectInstance";
import type { Offer } from "../ipc/generated/arrangement/Offer";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import type { TeamShape } from "../ipc/generated/arrangement/TeamShape";
import { SHAPE_WORDS, shapeRefusalText } from "./arrangementWords";
import { refusalText } from "./lifecycleWords";
import { teamMenuView as teamMenuViewOf, teamShapeOf, type TeamMenuItem, type TeamMenuSurface } from "./teamMenuView";

const attached: Team = { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/.wt/api" } };
const failed: Team = {
  id: "team-1",
  name: "api",
  location: { kind: "provisioning", intent: { repo: "/repo", path: "/repo/.wt/api", index: 1 }, error: "branch exists" },
};

const project = (members = 2): Project => ({
  id: "ws-1",
  instance: createProjectInstance(),
  name: "web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: "/repo/.wt",
  teams: [attached],
  panes: Array.from({ length: members }, (_, i) => ({
    id: `p${i + 1}`,
    agentType: "claude",
    team: { roleId: null, teamId: "team-1", role: `impl-${i + 1}` },
  })),
});

type Skip<K extends "suspend" | "resume"> = TeamActs[K]["skip"][number];
const acts = (
  suspend: { take?: string[]; skip?: Skip<"suspend">[] } = {},
  resume: { take?: string[]; skip?: Skip<"resume">[] } = {},
  gates: TeamGates | null = null,
): TeamActs => ({
  suspend: { take: suspend.take ?? [], skip: suspend.skip ?? [] },
  resume: { take: resume.take ?? [], skip: resume.skip ?? [] },
  gates,
});

const line = (items: TeamMenuItem[], action: TeamMenuItem["action"]) => items.find((item) => item.action === action);

const OPEN: Offer = { kind: "open" };
const refused = (refusal: Refusal): Offer => ({ kind: "refused", refusal });

/** team-1's shape as the arrangement's snapshot says it: the even grid of
 * p1, its lead, and p2 — nothing to undo — unless `over` says otherwise. */
const shape = (over: Partial<TeamShape> = {}): TeamShape => ({
  team: "team-1",
  custom: false,
  places: ["p1", "p2"],
  lead: "p1",
  offers: { even: refused({ kind: "alreadyEven" }), leadOthers: OPEN, undo: refused({ kind: "nothingToUndo" }) },
  undo: null,
  ...over,
});

/** A team's ⋯ over its even grid — the lines of its acts are the question. */
const teamMenuView = (w: Project, team: Team, a: TeamActs | null, surface: TeamMenuSurface) =>
  teamMenuViewOf(w, team, a, surface, shape());

describe("teamMenuView — one line-set for the card's ⋯ and the crumb's", () => {
  it("offers every line on both surfaces, the card leading with the team and the crumb with its agents, the team's shape after", () => {
    const live = acts({ take: ["p1"] }, { skip: ["running"] });
    expect(teamMenuView(project(), attached, live, "card").map((item) => item.action)).toEqual([
      "add-member",
      "rename",
      "change-directory",
      "resume",
      "suspend",
      "disband",
      "even-grid",
      "lead-others",
      "undo",
    ]);
    expect(teamMenuView(project(), attached, live, "crumb").map((item) => item.action)).toEqual([
      "resume",
      "suspend",
      "add-member",
      "rename",
      "change-directory",
      "disband",
      "even-grid",
      "lead-others",
      "undo",
    ]);
  });

  it("adds Retry last among the team's acts after a failed create, on both surfaces — the team's shape still after it", () => {
    for (const surface of ["card", "crumb"] as const) {
      const items = teamMenuView(project(), failed, acts({ skip: ["provisioning"] }), surface);
      const at = items.findIndex((item) => item.action === "retry");
      expect(items[at]).toEqual({ action: "retry", label: "Retry the worktree", refusal: null, separatorBefore: false });
      expect(items.slice(at + 1).map((item) => item.action)).toEqual(["even-grid", "lead-others", "undo"]);
    }
  });

  it("counts whom Resume takes, and keeps Suspend plain — the confirm carries its numbers", () => {
    const items = teamMenuView(project(), attached, acts({ take: ["p1"] }, { take: ["p2", "p3", "p4"] }), "card");
    expect(line(items, "resume")).toEqual({ action: "resume", label: "Resume 3 stopped agents", refusal: null, separatorBefore: false });
    expect(line(items, "suspend")).toEqual({ action: "suspend", label: "Suspend team", refusal: null, separatorBefore: false });
    const one = teamMenuView(project(), attached, acts({}, { take: ["p2"] }), "card");
    expect(line(one, "resume")?.label).toBe("Resume 1 stopped agent");
  });

  describe("a Resume with nobody to take says the real reason", () => {
    const refusal = (...skip: Skip<"resume">[]) =>
      line(teamMenuView(project(), attached, acts({}, { skip }), "card"), "resume");

    it("keeps the line, disabled, under its plain name", () => {
      expect(refusal("running")).toEqual({
        action: "resume",
        label: "Resume team",
        refusal: "No agent on this team is stopped.",
        separatorBefore: false,
      });
    });

    it("tells nobody-down apart from down-but-not-coming-back", () => {
      expect(refusal("running", "waking")?.refusal).toBe("No agent on this team is stopped.");
      expect(refusal("blocked")?.refusal).toBe("No stopped agent can be resumed — its folder is gone.");
      expect(refusal("blocked", "running", "blocked")?.refusal).toBe(
        "No stopped agent can be resumed — their folders are gone.",
      );
      expect(refusal("blocked", "remote")?.refusal).toBe("No stopped agent can be resumed right now.");
      expect(refusal("unavailable")?.refusal).toBe("No stopped agent can be resumed right now.");
    });

    it("says a reason the whole team shares in the single Resume's own sentence", () => {
      expect(refusal("provisioning")?.refusal).toBe("This team is still creating its worktree.");
      expect(refusal("archived")?.refusal).toBe(
        "This team is in an archived project — restore the project first.",
      );
    });

    it("says so for a team with nobody on it", () => {
      expect(refusal()?.refusal).toBe("This team has no agents.");
    });
  });

  describe("a Suspend with nobody to take says the real reason", () => {
    const refusal = (...skip: Skip<"suspend">[]) =>
      line(teamMenuView(project(), attached, acts({ skip }), "crumb"), "suspend")?.refusal;

    it("names nothing running, a running agent on a server, and a worktree still being made", () => {
      expect(refusal("stopped", "stopped")).toBe("Nothing on this team is running.");
      expect(refusal("stopped", "remote")).toBe(
        "Its running agents run on a remote server — stopping the local client would not park them.",
      );
      expect(refusal("provisioning")).toBe("This team is still creating its worktree.");
      expect(refusal()).toBe("This team has no agents.");
    });

    it("says another suspend is already taking them down, in the single Suspend's own sentence", () => {
      expect(refusal("stopped", "in-flight")).toBe("This team is already being suspended.");
      // A suspend already underway outranks one that could never park.
      expect(refusal("remote", "in-flight")).toBe("This team is already being suspended.");
    });
  });

  it("refuses both act lines, in one sentence, while an agent is still starting or stopping", () => {
    const waiting = acts({ skip: ["settling", "settling"] }, { skip: ["settling", "settling"] });
    for (const surface of ["card", "crumb"] as const) {
      const items = teamMenuView(project(), attached, waiting, surface);
      expect(line(items, "resume")).toEqual({
        action: "resume",
        label: "Resume team",
        refusal: "An agent on this team is still starting or stopping.",
        separatorBefore: false,
      });
      expect(line(items, "suspend")).toEqual({
        action: "suspend",
        label: "Suspend team",
        refusal: "An agent on this team is still starting or stopping.",
        separatorBefore: false,
      });
    }
  });

  it("offers nothing for a team the orchestrator no longer holds", () => {
    expect(teamMenuView(project(), attached, null, "card")).toEqual([]);
  });

  it("refuses a member to a full team in the cap's own message", () => {
    const items = teamMenuView(project(MAX_PANES), attached, acts(), "card");
    expect(line(items, "add-member")?.refusal).toBe(TEAM_FULL_MESSAGE);
    expect(line(teamMenuView(project(1), attached, acts(), "card"), "add-member")?.refusal).toBeNull();
  });

  describe("the lines the machine gates", () => {
    const open: TeamGates = { addMember: null, close: null, retry: null };

    it("keeps each line, refused in the words of what its intent would meet", () => {
      const leaving: TeamGates = { addMember: { kind: "targetLeaving" }, close: { kind: "alreadyClosing" }, retry: { kind: "busy" } };
      for (const surface of ["card", "crumb"] as const) {
        const items = teamMenuView(project(), failed, acts({}, {}, leaving), surface);
        expect(line(items, "add-member")?.refusal).toBe(refusalText({ kind: "targetLeaving" }));
        expect(line(items, "disband")?.refusal).toBe(refusalText({ kind: "alreadyClosing" }));
        expect(line(items, "retry")?.refusal).toBe(refusalText({ kind: "busy" }));
        expect(line(items, "rename")?.refusal).toBeNull();
        expect(line(items, "change-directory")?.refusal).toBe(refusalText({ kind: "targetLeaving" }));
      }
    });

    it("says the machine's reason before the cap's, and leaves open gates to the deck's own rules", () => {
      const archived: TeamGates = { ...open, addMember: { kind: "archived" } };
      expect(line(teamMenuView(project(MAX_PANES), attached, acts({}, {}, archived), "card"), "add-member")?.refusal).toBe(
        refusalText({ kind: "archived" }),
      );
      const items = teamMenuView(project(MAX_PANES), failed, acts({}, {}, open), "card");
      expect(line(items, "add-member")?.refusal).toBe(TEAM_FULL_MESSAGE);
      // A full team still moves, once it has a directory to move from.
      expect(line(items, "change-directory")?.refusal).toBe(refusalText({ kind: "provisioning" }));
      expect(line(teamMenuView(project(MAX_PANES), attached, acts({}, {}, open), "card"), "change-directory")?.refusal).toBeNull();
      expect(line(items, "disband")?.refusal).toBeNull();
      expect(line(items, "retry")?.refusal).toBeNull();
    });
  });
});

describe("the lines of a team's shape", () => {
  const live = acts({ take: ["p1"] });

  it("stand as a group of their own after the team's acts on both surfaces: a rule before the first, and before no other line", () => {
    for (const surface of ["card", "crumb"] as const) {
      for (const team of [attached, failed]) {
        const items = teamMenuViewOf(project(), team, live, surface, shape());
        expect(items.slice(-3).map((item) => item.action), surface).toEqual(["even-grid", "lead-others", "undo"]);
        expect(items.filter((item) => item.separatorBefore).map((item) => item.action), surface).toEqual(["even-grid"]);
      }
    }
  });

  it("word each line by the layout, never a pane or a role — a pane's name may be its terminal's title — and Undo by what it takes back", () => {
    const labels = (heard: TeamShape) => teamMenuViewOf(project(), attached, live, "crumb", heard).slice(-3).map((item) => item.label);
    expect(labels(shape())).toEqual(["Even grid", "Focus", "Undo"]);
    // No lead, or one that left the team: the same words.
    expect(labels(shape({ lead: null }))[1]).toBe("Focus");
    expect(labels(shape({ lead: "gone" }))[1]).toBe("Focus");
    expect(labels(shape({ undo: { kind: "leadOthers", lead: "p2" } }))[2]).toBe("Undo Focus");
    expect(labels(shape({ undo: { kind: "minimized", panes: ["p2"] } }))[2]).toBe("Undo Minimized");
    expect(labels(shape({ undo: { kind: "evenGrid" } }))[2]).toBe("Undo Even grid");
    expect(labels(shape({ undo: { kind: "moved", pane: "p2" } }))[2]).toBe("Undo Moved");
    expect(labels(shape({ undo: { kind: "swapped", pane: "p2" } }))[2]).toBe("Undo Swapped");
  });

  it("say why each is refused in the words of the machine's code, and nothing for one it offers", () => {
    const refusals = (offers: TeamShape["offers"]) =>
      teamMenuViewOf(project(), attached, live, "card", shape({ offers })).slice(-3).map((item) => item.refusal);
    const codes: Refusal[] = [
      { kind: "notRead" },
      { kind: "alreadyEven" },
      { kind: "noLead" },
      { kind: "tooFew", least: 2 },
      { kind: "nothingToUndo" },
    ];
    for (const code of codes) {
      expect(refusals({ even: refused(code), leadOthers: refused(code), undo: refused(code) }), code.kind).toEqual([
        shapeRefusalText(code),
        shapeRefusalText(code),
        shapeRefusalText(code),
      ]);
    }
    const tooFew: Refusal = { kind: "tooFew", least: 2 };
    expect(refusals({ even: OPEN, leadOthers: refused(tooFew), undo: OPEN })).toEqual([null, shapeRefusalText(tooFew), null]);
    expect(refusals({ even: refused({ kind: "alreadyEven" }), leadOthers: OPEN, undo: refused({ kind: "nothingToUndo" }) })).toEqual([
      shapeRefusalText({ kind: "alreadyEven" }),
      null,
      shapeRefusalText({ kind: "nothingToUndo" }),
    ]);
  });

  it("are all refused as not ready while the team's shape is not heard", () => {
    expect(teamMenuViewOf(project(), attached, live, "crumb", null).slice(-3)).toEqual([
      { action: "even-grid", label: "Even grid", refusal: SHAPE_WORDS.notReady, separatorBefore: true, ask: { intent: { kind: "evenGrid" }, asker: "crumb" } },
      { action: "lead-others", label: "Focus", refusal: SHAPE_WORDS.notReady, separatorBefore: false, ask: { intent: { kind: "leadOthers" }, asker: "crumb" } },
      { action: "undo", label: "Undo", refusal: SHAPE_WORDS.notReady, separatorBefore: false, ask: { intent: { kind: "undo" }, asker: "crumb" } },
    ]);
  });

  it("each ask its own intent, from the ⋯ they are on — the card's opens the team by it", () => {
    for (const surface of ["card", "crumb"] as const) {
      const asks = teamMenuViewOf(project(), attached, live, surface, shape())
        .slice(-3)
        .map((item) => ("ask" in item ? item.ask : null));
      expect(asks, surface).toEqual([
        { intent: { kind: "evenGrid" }, asker: surface },
        { intent: { kind: "leadOthers" }, asker: surface },
        { intent: { kind: "undo" }, asker: surface },
      ]);
    }
  });

  it("are not offered for a team the orchestrator no longer holds, its shape heard or not", () => {
    expect(teamMenuViewOf(project(), attached, null, "crumb", shape())).toEqual([]);
    expect(teamMenuViewOf(project(), attached, null, "card", null)).toEqual([]);
  });
});

describe("teamShapeOf", () => {
  it("reads a team's shape off the arrangement's snapshot, its file read or not — the machine's offers say whether it is", () => {
    const heard = { seen: 3, read: true, teams: [shape(), shape({ team: "team-2" })] };
    expect(teamShapeOf(heard, "team-1")).toBe(heard.teams[0]);
    expect(teamShapeOf(heard, "team-2")).toBe(heard.teams[1]);
    expect(teamShapeOf(heard, "team-3")).toBeNull();
    expect(teamShapeOf({ ...heard, read: false }, "team-1")).toBe(heard.teams[0]);
    expect(teamShapeOf(null, "team-1")).toBeNull();
  });
});
