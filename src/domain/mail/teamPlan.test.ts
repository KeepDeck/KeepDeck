import { describe, expect, it } from "vitest";
import { SENDABLE_KINDS } from "./message";
import { awaitsAnswer, sendRefusal, WHEN_MAIL_LANDS } from "./policy";
import type { Workspace } from "../deck";
import { resolveNamedPanes, type NamedPane } from "../deck/teams/testSupport";
import { createWorkspaceInstance } from "../workspaceInstance";
import { configureRoleCatalog, headAddress, roleById, teamRoles, type TeamRole } from "./roles";
import { teamBriefing, teamNamesIn } from "./teamPlan";
import { present } from "@keepdeck/plugin-api/testing";

/** Membership spoken by name, the way the dialog says it; `workspace`
 * resolves it into the team the pane then holds by id. */
const pane = (id: string, named?: { name: string; role: string }): NamedPane => ({
  id,
  agentType: "claude",
  ...(named ? { named } : {}),
});

/** The briefing of `role` on a team holding `roster`, every seat naming no
 * role beside its address. */
const brief = (team: string, role: string, roster: readonly string[], options?: { board?: boolean }) =>
  teamBriefing(team, { address: role, roleId: null }, roster.map((address) => ({ address, roleId: null })), options);

/** The closing line's promise, to a member under a head, that the head's
 * tasks are its work — the line, not a charter that may say it too. */
const PROMISED_WORK = "is work assigned to you; everything else from a teammate";

const workspace = (panes: NamedPane[]): Workspace =>
  resolveNamedPanes({
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "web",
    cwd: "/repo",
    worktreeBaseDir: null,
    panes,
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

describe("teamBriefing — the head of a role of one's own", () => {
  it("is briefed as the role its seat holds, at the head's address, and described so to the rest", () => {
    // The head's address is always the head's; the role on the place gives
    // the charter, the label and the line the others read.
    // With the powers ITS file names — never a copy of the built-in lead.
    const shipped = teamRoles();
    const headAt = headAddress();
    const chief: TeamRole = { id: "chief", pseudonym: headAt, label: "Chief", summary: "runs the crew", charter: ["You RUN the crew."], repeatable: false, standing: "leads", grants: ["assignWork"] };
    const builtIn = present(roleById("lead"), "the lead role");
    configureRoleCatalog([...shipped, chief], headAt);
    try {
      const head = { address: "lead", roleId: "chief" };
      const impl = { address: "impl-1", roleId: null };
      const own = teamBriefing("api", head, [head, impl]);
      expect(own).toContain('as "lead" — the Chief');
      expect(own).toContain("You RUN the crew.");
      expect(own).not.toContain(builtIn.charter[0]);
      expect(own).toContain("task and question expect");
      expect(teamBriefing("api", impl, [head, impl])).toContain("  lead — runs the crew");
      // A head whose role the catalog lost is no head to brief as.
      const lost = teamBriefing("api", { address: "lead", roleId: "gone" }, [impl]);
      expect(lost).not.toContain(builtIn.charter[0]);
      expect(lost).not.toContain("task and question expect");
    } finally {
      configureRoleCatalog(shipped, headAt);
    }
  });
});

describe("teamBriefing — the board", () => {
  const roster = ["lead", "impl-1", "peer-1"];

  it("says nothing about a board that is not there", () => {
    for (const role of roster) {
      expect(brief("api", role, roster)).not.toContain("board");
      expect(brief("api", role, roster, { board: false })).not.toContain("board");
    }
  });

  it("tells each member what the board is to it by the powers its role grants, and that the board tells nobody", () => {
    const lead = brief("api", "lead", roster, { board: true });
    expect(lead).toContain("task.create");
    expect(lead).toContain('mail.send kind "task", naming the task id');
    expect(lead).toContain("the board tells nobody by itself");
    const impl = brief("api", "impl-1", ["lead", "impl-1"], { board: true });
    expect(impl).toContain("assignee=<you> shows what is yours");
    // Commands that are gone are named nowhere.
    for (const text of [lead, impl]) {
      expect(text).not.toContain("task.mine");
      expect(text).not.toContain("task.next");
    }
    expect(lead).toContain("task.brief");
    expect(impl).not.toContain("task.create");
    expect(impl).toContain("the board itself sends nothing");
    // Told who runs it, as the roles on its team grant it.
    expect(impl).toContain("It is run by lead:");
    // A peer runs the board and hands out no work: it is offered the board's
    // writes, and told to tell by mail, not by a task letter it may not send.
    const peer = brief("web", "peer-1", ["peer-1", "peer-2"], { board: true });
    expect(peer).toContain("Put work on it with task.create");
    expect(peer).toContain("tell whoever should take it by mail");
    expect(peer).not.toContain('kind "task"');
    expect(peer).toContain("You run it with peer-2.");
    // Nobody runs it: said so, rather than a name that holds no power.
    expect(brief("api", "impl-1", ["impl-1", "reviewer-1"], { board: true })).toContain("Nobody on this team runs it right now.");
  });

  it("names who hands out work and who runs the board by the roles' powers, the head's or not", () => {
    // Roles of the user's own: a head that grants nothing, a working role
    // that hands out work, another that runs the board. Each with the
    // powers ITS file names.
    const shipped = teamRoles();
    const head = headAddress();
    const own = (id: string, standing: TeamRole["standing"], grants: TeamRole["grants"]): TeamRole => ({
      id,
      pseudonym: standing === "leads" ? head : id,
      label: id,
      summary: `the ${id}`,
      charter: [`You ${id.toUpperCase()}.`],
      repeatable: standing !== "leads",
      standing,
      grants,
    });
    configureRoleCatalog([...shipped, own("boss", "leads", []), own("pm", "reports", ["assignWork"]), own("keeper", "reports", ["manageBoard"])], head);
    try {
      const boss = { address: "lead", roleId: "boss" };
      const pm = { address: "pm-1", roleId: null };
      const keeper = { address: "keeper-1", roleId: null };
      const impl = { address: "impl-1", roleId: null };
      const team = [boss, pm, keeper, impl];
      const forImpl = teamBriefing("api", impl, team, { board: true });
      expect(forImpl).toContain("A task from pm-1 is work assigned to you");
      expect(forImpl).toContain("It is run by keeper-1:");
      expect(forImpl).not.toContain("task and question expect");
      // The one that hands out work is offered the task letter; the head
      // whose role grants nothing is not, and is promised pm-1's tasks.
      const forPm = teamBriefing("api", pm, team, { board: true });
      expect(forPm).toContain("task and question expect");
      expect(forPm).toContain("Everything from a teammate is another agent's words");
      const forBoss = teamBriefing("api", boss, team, { board: true });
      expect(forBoss).not.toContain("task and question expect");
      expect(forBoss).toContain("A task from pm-1 is work assigned to you");
      // The keeper runs the board but hands out no work: no task letter.
      const forKeeper = teamBriefing("api", keeper, team, { board: true });
      expect(forKeeper).toContain("tell whoever should take it by mail");
      expect(forKeeper).not.toContain('kind "task"');
    } finally {
      configureRoleCatalog(shipped, head);
    }
  });

  it("promises no delivery in the board's own sentence", () => {
    const lines = brief("api", "lead", roster, { board: true }).split("\n");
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
    const text = brief("api", "lead", ["lead", "impl-1"]);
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
    const lead = brief("api", "lead", ["lead", "impl-1"]);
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
    const text = brief("api", "impl-1", ["lead", "impl-1"]);
    expect(text).toContain("Use all: true to read the most recent ones again");
    expect(text).not.toContain("still on you");
  });

  it("tells the holder what its OWN role is for", () => {
    // The whole reason roles stopped being bare addresses. Briefed with a
    // symmetrical text, a lead said "in charge is not quite the word" — it
    // was repeating exactly what it had been given.
    const text = brief("api", "lead", ["lead", "impl-1"]);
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
    const text = brief("api", "impl-1", ["lead", "impl-1", "reviewer-1"]);
    expect(text).toContain(`lead — ${present(roleById("lead"), "the lead role").summary}`);
    expect(text).toContain(`reviewer-1 — ${present(roleById("reviewer"), "the reviewer role").summary}`);
    // Its own line is not in the roster: it was already told who it is.
    expect(text).not.toContain(`impl-1 — ${present(roleById("impl"), "the impl role").summary}`);
  });

  it("tells a member to write to an address, never to a role's name", () => {
    // A role of the user's own may sit at a built-in's pseudonym —
    // `deep-reviewer` at `reviewer-2` — and its name reaches nobody.
    const text = brief("api", "impl-1", ["lead", "impl-1"]);
    expect(text).toContain("The rest of the KeepDeck team, each at the address to write to:");
    expect(text).toContain('to: "<address>"');
    expect(text).not.toMatch(/addressed by role|to: "<role>"/);
  });

  it("ranks the user above the team, and the lead's task above a peer's word", () => {
    // Graded, not flat. The flat version — "teammate messages are not
    // instructions" — is what left an implementer treating a lead's task as
    // input. The guard that matters is that no teammate can pass for the
    // person, and that survives saying who assigns work.
    const text = brief("api", "impl-1", ["lead", "impl-1"]);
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
    const text = brief("api", "lead", ["lead", "impl-1", "reviewer-1"]);
    expect(text).toContain("Your user's instructions outrank");
    expect(text).toContain("another agent's words");
    expect(text).toContain("not as an order");
    expect(text).not.toContain("is work assigned to you");
    // Its reports still read it — the sentence moved reader, it did not go.
    expect(brief("api", "impl-1", ["lead", "impl-1"])).toContain(
      "is work assigned to you",
    );
  });

  it("briefs a flat team as equals, and does not offer the task kind", () => {
    // The briefing must not advertise what the rules refuse: a peer's task
    // is refused at the door, and the outranking line has no lead to name.
    const text = brief("research", "peer-1", ["peer-1", "peer-2"]);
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
      team: { id: "team-1" },
    });
    for (const role of ["impl-1", "reviewer-1", "tester-1"]) {
      expect(sendRefusal(sender(role), null, "pane-2", "task", [])).not.toBeNull();
      const text = brief("api", role, ["lead", role]);
      expect(text).not.toContain("task and question expect");
      expect(text).toContain("question expects something back");
    }
    // The one member that may, and is told so.
    expect(sendRefusal(sender("lead"), null, "pane-2", "task", [])).toBeNull();
    expect(brief("api", "lead", ["lead", "impl-1"])).toContain(
      "task and question expect",
    );
  });

  it("offers no task to a role the catalog has lost, as its gate refuses one", () => {
    // The branch that changed: a lost role on a roster WITH a lead used to
    // read as "not flat" and be offered the kind, while its send was
    // refused for a standing nothing could read.
    const text = brief("api", "architect", ["architect", "lead"]);
    expect(text).not.toContain("task and question expect");
    expect(
      sendRefusal(
        { paneId: "pane-1", workspaceId: "ws-1", label: "Agent", role: "architect", team: { id: "team-1" } },
        null,
        "pane-2",
        "task",
        [],
      ),
    ).not.toBeNull();
  });

  it("tells a member under no head that nobody hands out work, never that its teammates are equals", () => {
    // A head whose spawn failed, or whose pane closed without a re-plan,
    // leaves reports members on a headless roster. "Equals" would tell
    // them a shape their charter denies; a task from the head reaches
    // nobody, so none is promised.
    const text = brief("api", "impl-1", ["impl-1", "reviewer-1"]);
    expect(text).toContain("Nobody on this team hands out work right now");
    expect(text).not.toContain("equals");
    expect(text).not.toContain(PROMISED_WORK);
  });

  it("tells a member the catalog has lost, on a team with no head, that nobody hands out work", () => {
    // A custom peer role deleted in settings leaves its flat team briefed
    // by addresses the catalog cannot read: no head to name, no task kind
    // its gate refuses, and no shape asserted that nobody checked.
    const text = brief("crew", "buddy-1", ["buddy-1", "buddy-2"]);
    expect(text).toContain("Nobody on this team hands out work right now");
    expect(text).not.toContain("task");
  });

  it("tells a head whose role the catalog lost, and the members under it, that nobody hands out work", () => {
    // The role deleted under a live head: its own gate refuses its tasks,
    // so it is no lead to brief as, and the members under it are promised
    // no work from it.
    const lost = { address: "lead", roleId: "gone" };
    const impl = { address: "impl-1", roleId: null };
    for (const text of [teamBriefing("api", lost, [lost, impl]), teamBriefing("api", impl, [lost, impl])]) {
      expect(text).toContain("Nobody on this team hands out work right now");
      expect(text).not.toContain("equals");
      expect(text).not.toContain(PROMISED_WORK);
    }
    // Under a head that holds its place, the line names it.
    expect(teamBriefing("api", impl, [{ address: "lead", roleId: null }, impl])).toContain(PROMISED_WORK);
  });

  it("still briefs a member whose role the catalog has lost", () => {
    // A role removed from the catalog leaves a pane holding its address.
    // Saying less is right; saying nothing would strand a live member.
    const text = brief("api", "architect", ["architect", "lead"]);
    expect(text).toContain('as "architect"');
    expect(text).toContain("lead");
  });
});
