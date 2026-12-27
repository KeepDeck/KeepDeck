// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { RawArgs } from "../../domain/commands";
import { startDeck, type Answer, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { ADVICE } from "../../presentation/tasks/refusalWords";
import { listOf, recordOf } from "../../testing/values.test-support";

/**
 * Every answer the board's commands give an agent, whole, and every
 * refusal's words, over one board seeded by those commands on the app
 * itself. The transcripts are committed (`agentAnswers.golden.txt`,
 * `agentRefusals.golden.txt`), so a change of any answer is a line in a diff.
 *
 * Times, and the ids the app draws for its teams, are written as what they
 * stand for: they differ from run to run, and the answers around them do
 * not.
 */
describe("the board's answers to agents, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** Answer keys that hold a time. */
  const TIMES = new Set(["at", "created", "updated"]);
  /** The one form a time is answered in; any other stays to be seen. */
  const TIME = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/;

  /** `value` with its times, team ids and cursor's board id made stable. */
  function steady(value: unknown, teams: Map<string, string>): unknown {
    if (typeof value === "string") {
      const text = value.replace(/^(board\/\d+\/(?:project|team:[^/]+)\/).+$/, "$1<board>");
      return [...teams].reduce((result, [id, name]) => result.split(id).join(name), text);
    }
    if (Array.isArray(value)) return value.map((item) => steady(item, teams));
    if (typeof value === "object" && value !== null) {
      return Object.fromEntries(
        Object.entries(value).map(([key, field]) => [key, TIMES.has(key) && typeof field === "string" && TIME.test(field) ? "<time>" : steady(field, teams)]),
      );
    }
    return value;
  }

  /** Calls made from `panes`, by name, each written down with what it
   * answered: the transcript. */
  function recorder(d: Deck, panes: Readonly<Record<string, string>>, teams: Map<string, string>) {
    const lines: string[] = [];
    async function call(who: string, id: string, args: RawArgs = {}): Promise<Record<string, unknown> | null> {
      const pane = panes[who];
      if (pane === undefined) throw new Error(`no pane for ${who}`);
      const answer: Answer = await d.ask(pane, id, args);
      lines.push(`## ${who}: ${id} ${JSON.stringify(steady(args, teams))}`);
      if (!answer.ok) {
        lines.push(`refused: ${String(steady(answer.error.message, teams))}`, "");
        return null;
      }
      lines.push(JSON.stringify(steady(answer.value, teams), null, 2), "");
      return recordOf(answer.value, `${id}'s answer`);
    }
    return { call, lines };
  }

  /** A team on the root with its lead and impl-1, and a second team, two. */
  async function teams(d: Deck) {
    const { paneId: leadPane } = await d.agentUp();
    const teamId = d.pane(leadPane).team.teamId;
    const implPane = await d.memberUp(teamId, "impl-1");
    const cwd = join(host().work, "two");
    mkdirSync(cwd, { recursive: true });
    const two = await d.teamUp("two", { kind: "existing", cwd });
    const ids = new Map([
      [teamId, "<team-1>"],
      [two, "<team-2>"],
    ]);
    return { leadPane, implPane, teamId, two, ids };
  }

  it("are what the committed transcript says", async () => {
    deck = await startDeck(host());
    const d = deck;
    const { leadPane, implPane, teamId, two, ids } = await teams(d);
    const theirLead = await d.memberUp(two, "lead");
    const { call, lines } = recorder(d, { lead: leadPane, "impl-1": implPane, "their lead": theirLead }, ids);

    // Made.
    await call("lead", "task.create", { title: "Write the brief", body: "Two pages.", labels: "Docs,Copy Edit", priority: "high" });
    await call("lead", "task.create", { title: "Review the brief", blockedBy: "task-1", assignee: "impl-1" });
    await call("lead", "task.create", { title: "Docs", kind: "epic" });
    const parked = await call("lead", "task.create", { title: "Index the docs", parent: "task-3", status: "backlog" });
    await call("impl-1", "task.create", { title: "Mine", assignee: "lead" });
    await call("lead", "task.create", { title: "" });
    await call("lead", "task.create", { title: "Bad label", labels: "!!!" });
    await call("lead", "task.create", { title: "Too urgent", priority: "urgent" });
    await call("lead", "task.create", { title: "Nowhere", parent: "task-99" });

    // Read.
    await call("lead", "task.list", { status: "todo,backlog" });
    await call("lead", "task.list", {});
    await call("lead", "task.list", { status: "todo", label: "docs" });
    await call("lead", "task.list", { status: "todo,backlog", kind: "epic" });
    await call("lead", "task.list", { status: "backlog", parent: "task-3" });
    await call("lead", "task.list", { status: "nowhere" });
    await call("lead", "task.get", { id: "task-1" });
    await call("lead", "task.get", { id: "task-3" });
    await call("lead", "task.get", { id: "task-99" });
    await call("lead", "task.get", { id: "one" });

    // Worked.
    await call("impl-1", "task.update", { id: "task-1", status: "in-progress" });
    await call("impl-1", "task.comment", { id: "task-1", expectedAssignmentV: 1, body: "On it." });
    await call("impl-1", "task.update", { id: "task-1", expectedAssignmentV: 1, body: "Two pages, with figures." });
    await call("impl-1", "task.update", { id: "task-1", expectedAssignmentV: 1, status: "review" });
    await call("impl-1", "task.update", { id: "task-2", status: "in-progress" });
    await call("lead", "task.brief", {});
    await call("impl-1", "task.brief", {});
    await call("lead", "task.update", { id: "task-1", expectedAssignmentV: 1, status: "done" });
    await call("impl-1", "task.update", { id: "task-2", status: "in-progress" });
    await call("lead", "task.update", { id: "task-2", status: "done" });
    await call("lead", "task.update", { id: "task-3", status: "done" });
    await call("lead", "task.update", { id: "task-1" });
    await call("lead", "task.update", { id: "task-4", labels: "docs", priority: "low" });
    await call("impl-1", "task.update", { id: "task-4", assignee: "lead" });
    await call("lead", "task.duplicate", { id: "task-1", expectedAssignmentV: 1 });

    // Its past.
    await call("lead", "task.history", { id: "task-1" });
    await call("lead", "task.history", { id: "task-1", kind: "comments" });
    await call("lead", "task.history", { id: "task-1", kind: "briefs" });
    await call("lead", "task.history", { id: "task-1", field: "status" });
    await call("lead", "task.history", { id: "task-1", kind: "bogus" });
    // Refused as a field no task has.
    await call("lead", "task.history", { id: "task-1", field: "bogus" });
    await call("lead", "task.since", { since: String(parked?.rev) });
    await call("lead", "task.since", { since: "yesterday" });
    // Refused as a mark past the board's count.
    await call("lead", "task.since", { since: "999999" });
    await call("lead", "task.search", { query: "brief" });
    await call("lead", "task.search", { query: "figures", status: "done" });
    await call("lead", "task.search", {});

    // The old unversioned handoff is refused. A direct handoff keeps the parent.
    await call("impl-1", "task.transfer", { id: "task-4", to: "project", expectedAssignmentV: 0 });
    await call("lead", "task.transfer", { id: "task-2", to: "two" });
    const handed = await call("lead", "task.transfer", { id: "task-4", to: two, expectedAssignmentV: 0 });
    expect(handed).toMatchObject({ teamId: two, assignmentV: 1 });
    await call("lead", "task.transfer", { id: "task-4", to: teamId, expectedAssignmentV: 1 });
    await call("lead", "task.list", { status: "backlog", scope: "project" });
    await call("their lead", "task.history", { id: "task-4", field: "team" });
    await call("lead", "task.since", { since: String(parked?.rev), scope: "project" });
    // An agent cannot act on behalf of another team.
    await call("lead", "task.transfer", { id: "task-5", to: "two", team: "two" });
    await call("lead", "task.duplicate", { id: "task-5", team: "two" });
    await call("lead", "task.get", { id: "task-4" });
    await call("lead", "task.list", { status: "todo", team: "two" });

    // A task found in two of its comments is one hit.
    await call("lead", "task.comment", { id: "task-5", body: "Read the brief before the brief is read." });
    await call("lead", "task.comment", { id: "task-5", body: "The brief again." });
    await call("lead", "task.search", { query: "brief" });

    await expect(lines.join("\n")).toMatchFileSnapshot("./agentAnswers.golden.txt");
  });

  it("send an agent only to calls that are answered", async () => {
    deck = await startDeck(host());
    const d = deck;
    const { leadPane, implPane } = await teams(d);
    const made = async (args: RawArgs) => {
      const answer = await d.ask(leadPane, "task.create", args);
      if (!answer.ok) throw new Error(answer.error.message);
      return String(recordOf(answer.value, "the task made").id);
    };
    const epic = await made({ title: "Ship it", kind: "epic" });
    const under = await made({ title: "Pack it", parent: epic, assignment: "none" });
    const theirs = await made({ title: "Yours", assignee: "impl-1" });

    // One for every advice there is: the call refused, and what the call it
    // is sent to answers with.
    const every: Record<keyof typeof ADVICE, { pane: string; id: string; args: RawArgs; finds: string[] }> = {
      "epic-has-open-work": { pane: leadPane, id: "task.update", args: { id: epic, status: "done" }, finds: [under] },
      "manages-no-board": { pane: implPane, id: "task.brief", args: {}, finds: [theirs] },
    };
    for (const [kind, { pane, id, args, finds }] of Object.entries(every)) {
      const refused = await d.ask(pane, id, args);
      if (refused.ok) throw new Error(`${kind}: ${id} was not refused`);
      const said = /(task\.\w+)((?: \w+=[^\s)]+)+)/.exec(refused.error.message);
      if (said === null) throw new Error(`${kind} advises no call: ${refused.error.message}`);
      const advised = Object.fromEntries(said[2].trim().split(" ").map((arg) => arg.split("=")));
      const answer = await d.ask(pane, said[1], advised);
      if (!answer.ok) throw new Error(`${said[0]}: ${answer.error.message}`);
      const found = listOf(recordOf(answer.value, "the list").tasks, "its tasks").map((task) => recordOf(task, "a task").id);
      expect(found, kind).toEqual(finds);
    }
  });

  it("refuse and answer the rest of what an agent may ask as the committed transcript says", async () => {
    deck = await startDeck(host());
    const d = deck;
    const { leadPane, implPane, two, ids } = await teams(d);
    const theirLead = await d.memberUp(two, "lead");
    const { call, lines } = recorder(d, { lead: leadPane, "impl-1": implPane, "their lead": theirLead }, ids);

    // Whose a task is.
    await call("lead", "task.create", { title: "Blocker A" });
    await call("lead", "task.create", { title: "Blocker B", blockedBy: "task-1" });
    await call("lead", "task.create", { title: "The lead's own", assignee: "lead" });
    await call("impl-1", "task.update", { id: "task-3", status: "in-progress" });
    await call("impl-1", "task.update", { id: "task-1", status: "in-progress" });
    await call("impl-1", "task.update", { id: "task-1", expectedAssignmentV: 1, status: "done" });
    await call("lead", "task.update", { id: "task-1", expectedAssignmentV: 1, status: "in-progress" });
    await call("lead", "task.update", { id: "task-2", assignee: "impl-9" });
    await call("impl-1", "task.update", { id: "task-2", labels: "mine" });
    await call("impl-1", "task.update", { id: "task-1", expectedAssignmentV: 1, labels: "Mine, Copy Edit" });

    // Blockers.
    await call("lead", "task.update", { id: "task-1", expectedAssignmentV: 1, expectedBlockers: "", blockedBy: "task-1" });
    await call("lead", "task.update", { id: "task-1", expectedAssignmentV: 1, expectedBlockers: "", blockedBy: "task-2" });
    await call("lead", "task.update", { id: "task-1", expectedAssignmentV: 1, expectedBlockers: "", blockedBy: "task-99" });
    await call("their lead", "task.create", { title: "Theirs" });
    await call("lead", "task.update", { id: "task-2", expectedBlockers: "task-1", blockedBy: "task-4" });
    await call("lead", "task.update", { id: "task-2", artifacts: "art-1,art-2" });

    // Fields and their caps.
    await call("lead", "task.create", { title: "x".repeat(121) });
    await call("lead", "task.create", { title: "Too many", labels: "a,b,c,d,e,f" });
    await call("lead", "task.create", { title: "Done at once", status: "done" });

    // Parents, some made by the word an older prompt still sends.
    await call("lead", "task.create", { title: "Ship it", kind: "epic" });
    await call("lead", "task.create", { title: "Nowhere", parent: "task-99" });
    await call("lead", "task.create", { title: "An epic in an epic", kind: "epic", parent: "task-5" });
    const theirEpic = String((await call("their lead", "task.create", { title: "Their epic", kind: "epic" }))?.id);
    await call("lead", "task.create", { title: "Under theirs", parent: theirEpic });
    await call("lead", "task.update", { id: "task-2", parent: "task-5", parentAssignmentV: 0, expectedParent: "none", expectedAssignmentV: 0 });
    await call("lead", "task.list", { status: "todo,in-progress", parent: "task-5" });
    await call("lead", "task.duplicate", { id: "task-5" });
    const epic = await call("lead", "task.create", { title: "Closed epic", kind: "epic" });
    const closed = String(epic?.id);
    let version = epic?.assignmentV;
    for (const status of ["in-progress", "review", "done"]) {
      const moved = await call("lead", "task.update", { id: closed, status, expectedAssignmentV: version });
      expect(moved?.status).toBe(status);
      version = moved?.assignmentV;
    }
    await call("lead", "task.create", { title: "Too late", parent: closed, parentAssignmentV: version });
    await call("lead", "task.update", { id: "task-2", parent: "" });
    await call("lead", "task.update", { id: "task-2", assignee: "" });
    await call("lead", "task.update", { id: "task-2", body: "" });
    await call("lead", "task.history", { id: "task-2", kind: "comments", field: "status" });
    await call("lead", "task.update", { id: "task-2", parent: "none", expectedParent: "task-5", oldParentAssignmentV: 0, expectedAssignmentV: 0 });

    // A copy made once its source's blocker was cancelled.
    await call("lead", "task.update", { id: "task-1", expectedAssignmentV: 1, status: "cancelled" });
    await call("lead", "task.duplicate", { id: "task-2" });

    // Read back, by assignee and by time.
    await call("lead", "task.list", { status: "todo,in-progress", assignee: "pool" });
    await call("lead", "task.list", { status: "todo,in-progress,cancelled", assignee: "lead" });
    await call("lead", "task.since", { since: "2020-01-01T00:00" });

    // Closed work cannot change hands. The team that takes open work
    // must use the new version for subsequent changes.
    await call("lead", "task.transfer", { id: "task-1", to: "project", expectedAssignmentV: 1 });
    await call("lead", "task.create", { title: "Shared", parent: "task-5", assignment: "none" });
    await call("lead", "task.transfer", { id: "task-2", to: "project", expectedAssignmentV: 0 });
    await call("lead", "task.transfer", { id: "task-2", to: two, expectedAssignmentV: 1 });
    const taken = await call("their lead", "task.transfer", { id: "task-2", to: two, expectedAssignmentV: 1 });
    expect(taken).toMatchObject({ teamId: two, assignmentV: 2 });
    await call("their lead", "task.comment", { id: "task-2", body: "No version" });
    await call("their lead", "task.update", { id: "task-2", assignee: "lead", expectedAssignmentV: 2 });
    await call("their lead", "task.list", { status: "todo,in-progress" });

    // A working role's own: what its copy leaves at its default, a move
    // that is the lead's, and a parent managed by another team.
    const hers = String((await call("lead", "task.create", { title: "Hers", assignee: "impl-1", labels: "docs" }))?.id);
    await call("impl-1", "task.duplicate", { id: hers });
    await call("impl-1", "task.update", { id: hers, status: "in-progress" });
    await call("impl-1", "task.update", { id: hers, status: "cancelled" });
    await call("lead", "task.update", { id: hers, parent: theirEpic, expectedParent: "none", expectedAssignmentV: 0 });

    // Work held by a parent that waits, however deep; then begun, and what
    // that does to those over it.
    const sign = String((await call("lead", "task.create", { title: "Sign the build" }))?.id);
    const release = String((await call("lead", "task.create", { title: "Release", blockedBy: sign }))?.id);
    const pack = String((await call("lead", "task.create", { title: "Pack it", parent: release }))?.id);
    const notes = String((await call("lead", "task.create", { title: "Write the notes", parent: pack, assignee: "impl-1" }))?.id);
    await call("impl-1", "task.update", { id: notes, status: "in-progress" });
    await call("lead", "task.update", { id: notes, status: "in-progress" });
    await call("impl-1", "task.get", { id: notes });
    await call("lead", "task.update", { id: release, parent: notes, expectedParent: "none", expectedAssignmentV: 0 });
    await call("lead", "task.create", { title: "Before and after", parent: pack, blockedBy: release });
    await call("lead", "task.update", { id: release, expectedBlockers: sign, blockedBy: "" });
    await call("impl-1", "task.update", { id: notes, status: "in-progress" });
    await call("lead", "task.search", { query: "pack release", kind: "epic" });
    await call("lead", "task.list", { status: "in-progress", kind: "epic" });
    await call("lead", "task.update", { id: release, status: "todo" });
    await call("lead", "task.create", { title: "A story", kind: "story" });

    await expect(lines.join("\n")).toMatchFileSnapshot("./agentRefusals.golden.txt");
  });
});
