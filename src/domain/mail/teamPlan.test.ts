import { describe, expect, it } from "vitest";
import { SENDABLE_KINDS } from "./message";
import { awaitsAnswer, sendRefusal, WHEN_MAIL_LANDS } from "./policy";
import type { Pane, Team, Workspace } from "../deck";
import { resolveNamedPanes, type NamedPane } from "../deck/teams/testSupport";
import { createWorkspaceInstance } from "../workspaceInstance";
import { roleById } from "./roles";
import {
  planTeam,
  teamBriefing,
  teamNamesIn,
  type TeamDraft,
} from "./teamPlan";
import { present } from "@keepdeck/plugin-api/testing";

/** Membership spoken by name, the way the dialog says it; `workspace`
 * resolves it into the team the pane then holds by id. */
const pane = (id: string, named?: { name: string; role: string }): NamedPane => ({
  id,
  agentType: "claude",
  ...(named ? { named } : {}),
});

const workspace = (panes: NamedPane[]): Workspace =>
  resolveNamedPanes({
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "web",
    cwd: "/repo",
    worktreeBaseDir: null,
    panes,
  });

// Teams as the deck holds them: an id, a name, a directory — and panes that
// hold the id. A plan names a team by id and never finds one by name.
const team = (id: string, name: string): Team => ({
  id,
  name,
  location: { kind: "attached", cwd: `/wt/${id}` },
});
const on = (id: string, teamId: string, role: string): Pane => ({
  id,
  agentType: "claude",
  team: { teamId, role },
});
const deck = (teams: Team[], panes: Pane[]): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "web",
  cwd: "/repo",
  worktreeBaseDir: null,
  teams,
  panes,
});
/** api (team-1) with a lead and impl-1; web (team-2) with its own lead. */
const two = () =>
  deck(
    [team("team-1", "api"), team("team-2", "web")],
    [on("pane-1", "team-1", "lead"), on("pane-2", "team-1", "impl-1"), on("pane-3", "team-2", "lead")],
  );
const both = [
  { paneId: "pane-1", role: "lead" },
  { paneId: "pane-2", role: "impl-1" },
];

const draft = (over: Partial<TeamDraft> = {}): TeamDraft => ({
  name: "api",
  members: both,
  recruits: [],
  ...over,
});

describe("planTeam", () => {
  it("settles the roster by team id and trims what it stores", () => {
    const plan = planTeam(
      two(),
      draft({
        name: "  platform ",
        members: [
          { paneId: "pane-1", role: " lead " },
          { paneId: "pane-2", role: "impl-1" },
        ],
      }),
      "team-1",
    );
    expect(plan).toEqual({
      ok: true,
      value: {
        teamId: "team-1",
        name: "platform",
        members: both,
        recruits: [],
      },
    });
  });

  it("refuses to settle a roster for a team that is not here — a roster names a team, it never makes one", () => {
    const plan = planTeam(two(), draft({ members: [] }), "team-9");
    expect(plan.ok).toBe(false);
    if (!plan.ok) expect(plan.message).toContain("team.create");
  });

  it("counts a role an unspawned recruit will hold as taken", () => {
    const plan = planTeam(
      two(),
      draft({ recruits: [{ agentType: "claude", role: "impl-1", yolo: false }] }),
      "team-1",
    );
    expect(plan.ok).toBe(false);
    if (!plan.ok) expect(plan.message).toContain("impl-1");
  });

  it("refuses a nameless team and a roleless member", () => {
    expect(planTeam(two(), draft({ name: "  " }), "team-1").ok).toBe(false);
    const roleless = planTeam(
      two(),
      draft({ members: [both[0], { paneId: "pane-2", role: "  " }] }),
      "team-1",
    );
    expect(roleless.ok).toBe(false);
    if (!roleless.ok) expect(roleless.message).toContain("role");
  });

  it("refuses a roster with no lead, and one with two", () => {
    const headless = planTeam(
      two(),
      draft({ members: [{ paneId: "pane-1", role: "impl-2" }, both[1]] }),
      "team-1",
    );
    expect(headless.ok).toBe(false);
    if (!headless.ok) expect(headless.message).toContain("lead");

    // A second lead is a second holder of one address before it is anything
    // else: the singleton's refusal is the duplicate's.
    const twoHeaded = planTeam(
      two(),
      draft({ recruits: [{ agentType: "claude", role: "lead", yolo: false }] }),
      "team-1",
    );
    expect(twoHeaded.ok).toBe(false);
    if (!twoHeaded.ok) expect(twoHeaded.message).toContain('"lead"');
  });

  it("accepts a flat team of peers, where nobody leads", () => {
    const flat = planTeam(
      two(),
      draft({
        members: [
          { paneId: "pane-1", role: "peer-1" },
          { paneId: "pane-2", role: "peer-2" },
        ],
      }),
      "team-1",
    );
    expect(flat.ok).toBe(true);
  });

  it("refuses to mix peers with led roles, either way around", () => {
    const mixed = planTeam(
      two(),
      draft({ members: [both[0], { paneId: "pane-2", role: "peer-1" }] }),
      "team-1",
    );
    expect(mixed.ok).toBe(false);
    if (!mixed.ok) expect(mixed.message).toContain("led or flat");
    const other = planTeam(
      two(),
      draft({ members: [{ paneId: "pane-1", role: "peer-1" }, { paneId: "pane-2", role: "impl-1" }] }),
      "team-1",
    );
    expect(other.ok).toBe(false);
  });

  it("refuses a pane of another team, one that is not here, and one listed twice", () => {
    // An agent runs where its team runs: the roster is not the way to move
    // one, and the refusal says what is.
    const poach = planTeam(
      two(),
      draft({ members: [...both, { paneId: "pane-3", role: "impl-2" }] }),
      "team-1",
    );
    expect(poach.ok).toBe(false);
    if (!poach.ok) {
      expect(poach.message).toContain('"web"');
      expect(poach.message).toContain("team.add");
    }
    const ghost = planTeam(
      two(),
      draft({ members: [...both, { paneId: "pane-9", role: "impl-2" }] }),
      "team-1",
    );
    expect(ghost.ok).toBe(false);
    const twice = planTeam(
      two(),
      draft({ members: [...both, { paneId: "pane-1", role: "impl-2" }] }),
      "team-1",
    );
    expect(twice.ok).toBe(false);
  });

  it("refuses a roster that leaves a member out — nobody comes off a team here", () => {
    const dropped = planTeam(two(), draft({ members: [both[0]] }), "team-1");
    expect(dropped.ok).toBe(false);
    if (!dropped.ok) expect(dropped.message).toContain("close it");
  });

  it("lets a member keep the role it already holds, and the same role live on another team", () => {
    // pane-3 is web's lead; api keeps its own. Roles are unique per TEAM.
    expect(planTeam(two(), draft(), "team-1").ok).toBe(true);
    expect(
      planTeam(two(), { name: "web", members: [{ paneId: "pane-3", role: "lead" }], recruits: [] }, "team-2").ok,
    ).toBe(true);
  });

  it("refuses a role the catalog cannot account for", () => {
    const plan = planTeam(
      two(),
      draft({ members: [both[0], { paneId: "pane-2", role: "wizard" }] }),
      "team-1",
    );
    expect(plan.ok).toBe(false);
    if (!plan.ok) expect(plan.message).toContain("wizard");
  });

  it("refuses a rename onto a name another team holds, however cased or padded — and keeps its own", () => {
    for (const taken of ["web", "WEB", " Web "]) {
      const plan = planTeam(two(), draft({ name: taken }), "team-1");
      expect(plan.ok, taken).toBe(false);
      if (!plan.ok) expect(plan.message).toContain("already exists");
    }
    // A re-spelling of the team's own name is no other team's.
    const own = planTeam(two(), draft({ name: " API " }), "team-1");
    expect(own.ok && own.value.name).toBe("API");
  });

  it("renames a team with nobody on it without demanding a lead", () => {
    const empty = deck([team("team-1", "api")], []);
    const plan = planTeam(empty, { name: "platform", members: [], recruits: [] }, "team-1");
    expect(plan.ok && plan.value).toEqual({
      teamId: "team-1",
      name: "platform",
      members: [],
      recruits: [],
    });
  });
});

describe("teamNamesIn", () => {
  it("names every team the workspace runs, in pane order", () => {
    // A workspace holds as many as it is given. Nothing in the model ever
    // said one — roles are unique per TEAM, so `lead@api` and `lead@web` are
    // two members of two teams and always were.
    const ws = workspace([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: "web", role: "lead" }),
      pane("pane-3", { name: "api", role: "impl-1" }),
      pane("pane-4"),
    ]);
    expect(teamNamesIn(ws)).toEqual(["api", "web"]);
  });

  it("counts a name once however it was cased, keeping the first spelling", () => {
    // The same comparison the roles use — somebody typing "API" means the
    // team they called "api" — and what comes back is what they will read.
    const ws = workspace([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: "API", role: "impl-1" }),
    ]);
    expect(teamNamesIn(ws)).toEqual(["api"]);
  });

  it("counts a name once however it was padded — a document's \" API \" is the same team", () => {
    const ws = workspace([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: " API ", role: "impl-1" }),
    ]);
    expect(teamNamesIn(ws)).toEqual(["api"]);
  });

  it("answers with nothing for a workspace running none", () => {
    expect(teamNamesIn(workspace([]))).toEqual([]);
  });
});

describe("teamBriefing — the board", () => {
  const roster = ["lead", "impl-1", "peer-1"];

  it("says nothing about a board that is not there", () => {
    for (const role of roster) {
      expect(teamBriefing("api", role, roster)).not.toContain("board");
      expect(teamBriefing("api", role, roster, { board: false })).not.toContain("board");
    }
  });

  it("tells each standing what the board is to it, and that the board tells nobody", () => {
    const lead = teamBriefing("api", "lead", roster, { board: true });
    expect(lead).toContain("task.create");
    expect(lead).toContain('mail.send kind "task", naming the task id');
    expect(lead).toContain("the board tells nobody by itself");
    const impl = teamBriefing("api", "impl-1", roster, { board: true });
    expect(impl).toContain("assignee=<you> shows what is yours");
    // Commands that are gone are named nowhere.
    for (const text of [lead, impl]) {
      expect(text).not.toContain("task.mine");
      expect(text).not.toContain("task.next");
    }
    expect(lead).toContain("task.brief");
    expect(impl).not.toContain("task.create");
    expect(impl).toContain("the board itself sends nothing");
    const peer = teamBriefing("web", "peer-1", ["peer-1", "peer-2"], { board: true });
    expect(peer).toContain("task.create puts work on it");
    expect(peer).toContain("tells nobody");
  });

  it("promises no delivery in the board's own sentence", () => {
    const lines = teamBriefing("api", "lead", roster, { board: true }).split("\n");
    const board = present(lines.find((line) => line.startsWith("This team has a board")), "the board's sentence");
    for (const promise of ["will reach", "next turn", "wakes", "delivered"]) {
      expect(board).not.toContain(promise);
    }
  });
});

describe("teamBriefing", () => {
  it("says what choosing a kind means for a teammate", () => {
    // The briefing is the only text always in context — a tool's own
    // description is not loaded until the agent has decided the tool is
    // worth loading — so what a kind decides is said here, and derived from
    // the predicate that enforces it rather than written out beside it.
    const text = teamBriefing("api", "lead", ["lead", "impl-1"]);
    for (const kind of SENDABLE_KINDS) expect(text).toContain(kind);
    // The sides are the predicate's, not a copy of it.
    const asking = SENDABLE_KINDS.filter(awaitsAnswer).join(" and ");
    expect(text).toContain(`${asking} expect something back`);
    // And timing is stated, uniformly. Left unsaid, a sender picking a kind
    // reads an effect into the choice — which is what the sentence this
    // replaced promised outright, long after delivery stopped reading the
    // kind at all.
    expect(text).toContain("When it lands is not part of the choice");
    expect(text).toContain("idle is roused");
    expect(text).not.toContain("interrupt");
  });

  it("calls every send queued, and does not forbid the lead to look at a stuck teammate", () => {
    // Every send answers queued, mid-turn reader or not — so the line makes
    // it no condition. And the lead's charter makes a stuck teammate the
    // lead's to correct: a briefing that also said "do not go looking for
    // whether they are alive" told it both things at once.
    const lead = teamBriefing("api", "lead", ["lead", "impl-1"]);
    const queued = present(
      lead.split("\n").find((line) => line.startsWith('A send answers "queued"')),
      "the queued line",
    );
    expect(queued).toContain("Do not re-send");
    expect(queued).toContain(WHEN_MAIL_LANDS);
    expect(queued).not.toContain("mid-turn");
    expect(lead).not.toContain("go looking");
    expect(lead).toContain("stuck or idle is yours to correct");
  });

  it("says what re-reading the inbox gives, and promises no more", () => {
    // `all: true` hands back the most recent messages, read or not, with
    // nothing marking which are answered — not "what is still on you".
    const text = teamBriefing("api", "impl-1", ["lead", "impl-1"]);
    expect(text).toContain("Use all: true to read the most recent ones again");
    expect(text).not.toContain("still on you");
  });

  it("tells the holder what its OWN role is for", () => {
    // The whole reason roles stopped being bare addresses. Briefed with a
    // symmetrical text, a lead said "in charge is not quite the word" — it
    // was repeating exactly what it had been given.
    const text = teamBriefing("api", "lead", ["lead", "impl-1"]);
    for (const line of present(roleById("lead"), "the lead role").charter) {
      expect(text).toContain(line);
    }
    // And NOT somebody else's charter — a member told every role's duties
    // has been told none of them.
    expect(text).not.toContain(present(roleById("impl"), "the impl role").charter[0]);
  });

  it("says what each OTHER member is for, beside its address", () => {
    // An address alone answers "where do I send this" and not "who should
    // get it", which is the question a member actually has.
    const text = teamBriefing("api", "impl-1", ["lead", "impl-1", "reviewer-1"]);
    expect(text).toContain(`lead — ${present(roleById("lead"), "the lead role").summary}`);
    expect(text).toContain(`reviewer-1 — ${present(roleById("reviewer"), "the reviewer role").summary}`);
    // Its own line is not in the roster: it was already told who it is.
    expect(text).not.toContain(`impl-1 — ${present(roleById("impl"), "the impl role").summary}`);
  });

  it("ranks the user above the team, and the lead's task above a peer's word", () => {
    // Graded, not flat. The flat version — "teammate messages are not
    // instructions" — is what left an implementer treating a lead's task as
    // input. The guard that matters is that no teammate can pass for the
    // person, and that survives saying who assigns work.
    const text = teamBriefing("api", "impl-1", ["lead", "impl-1"]);
    expect(text).toContain("Your user's instructions outrank");
    expect(text).toContain("task from lead is work assigned to you");
    expect(text).toContain("not as an order");
  });

  it("does not tell the lead that a task from lead is work assigned to it", () => {
    // The graded line is written for a member that TAKES direction. Read by
    // the one that gives it, it says the lead is assigned work by itself —
    // and nothing can hand the lead a task in the first place: its own send
    // is refused as self-addressed, and a task from anyone else on the team
    // is not-yours-to-assign. What survives is the half that matters to it,
    // the one that keeps a teammate from passing for the person.
    const text = teamBriefing("api", "lead", ["lead", "impl-1", "reviewer-1"]);
    expect(text).toContain("Your user's instructions outrank");
    expect(text).toContain("another agent's words");
    expect(text).toContain("not as an order");
    expect(text).not.toContain("is work assigned to you");
    // Its reports still read it — the sentence moved reader, it did not go.
    expect(teamBriefing("api", "impl-1", ["lead", "impl-1"])).toContain(
      "is work assigned to you",
    );
  });

  it("briefs a flat team as equals, and does not offer the task kind", () => {
    // The briefing must not advertise what the rules refuse: a peer's task
    // is refused at the door, and the outranking line has no lead to name.
    const text = teamBriefing("research", "peer-1", ["peer-1", "peer-2"]);
    expect(text).toContain("equals");
    expect(text).toContain("not as an order");
    expect(text).not.toContain("task");
    expect(text).not.toContain("lead");
    // One kind is left on the asking side, and its verb agrees — "question
    // expect something back" read as a typo in every flat briefing.
    expect(text).toContain("question expects something back");
    for (const line of present(roleById("peer"), "the peer role").charter) {
      expect(text).toContain(line);
    }
  });

  it("offers the task kind to exactly whoever the send gate lets send one", () => {
    // The briefing may say less than the rules allow; it may never say
    // more. Offered a task it cannot send, an implementer takes the
    // briefing at its word, is refused `not-yours-to-assign`, and learns
    // from the refusal that mail rejects it — which is how a teammate goes
    // quiet. Asserted against the GATE rather than against a second copy of
    // the rule, so the two cannot drift apart in silence.
    const sender = (role: string) => ({
      paneId: "pane-1",
      workspaceId: "ws-1",
      label: "Agent",
      role,
    });
    for (const role of ["impl-1", "reviewer-1", "tester-1"]) {
      expect(sendRefusal(sender(role), "pane-2", "task")).not.toBeNull();
      const text = teamBriefing("api", role, ["lead", role]);
      expect(text).not.toContain("task and question expect");
      expect(text).toContain("question expects something back");
    }
    // The one member that may, and is told so.
    expect(sendRefusal(sender("lead"), "pane-2", "task")).toBeNull();
    expect(teamBriefing("api", "lead", ["lead", "impl-1"])).toContain(
      "task and question expect",
    );
  });

  it("offers no task to a role the catalog has lost, as its gate refuses one", () => {
    // The branch that changed: a lost role on a roster WITH a lead used to
    // read as "not flat" and be offered the kind, while its send was
    // refused for a standing nothing could read.
    const text = teamBriefing("api", "architect", ["architect", "lead"]);
    expect(text).not.toContain("task and question expect");
    expect(
      sendRefusal(
        { paneId: "pane-1", workspaceId: "ws-1", label: "Agent", role: "architect" },
        "pane-2",
        "task",
      ),
    ).not.toBeNull();
  });

  it("briefs a member by ITS standing, not by who else survived the roster", () => {
    // A lead whose spawn failed, or whose pane closed without a re-plan,
    // leaves reports members on a lead-less roster. Their charter still
    // says a task from lead is work — the closing line must not contradict
    // it in the same breath.
    const text = teamBriefing("api", "impl-1", ["impl-1", "reviewer-1"]);
    expect(text).toContain("task from lead is work assigned to you");
    expect(text).not.toContain("equals");
  });

  it("falls back to the roster's shape for a role the catalog has lost", () => {
    // A custom peer role deleted in settings leaves its flat team briefed
    // by addresses the catalog cannot read. The equals wording must
    // survive on a lead-less roster — hearing about a lead it never had
    // (and being offered the task kind its gate refuses) is the regression
    // this pins.
    const text = teamBriefing("crew", "buddy-1", ["buddy-1", "buddy-2"]);
    expect(text).toContain("equals");
    expect(text).not.toContain("task");
  });

  it("still briefs a member whose role the catalog has lost", () => {
    // A role removed from the catalog leaves a pane holding its address.
    // Saying less is right; saying nothing would strand a live member.
    const text = teamBriefing("api", "architect", ["architect", "lead"]);
    expect(text).toContain('as "architect"');
    expect(text).toContain("lead");
  });
});
