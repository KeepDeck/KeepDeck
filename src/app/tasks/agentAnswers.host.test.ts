// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { RawArgs } from "../../domain/commands";
import { startDeck, type Answer, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { recordOf } from "../../testing/values.test-support";

/**
 * Every answer the board's commands give an agent, whole, and every
 * refusal's words, over one board seeded by those commands on the app
 * itself. The transcript is committed (`agentAnswers.golden.txt`). When
 * the commands move onto the boards' machines it must stay as it is, but
 * for the two refusals that are new there: a history read of a field no
 * task has, and a since mark past the board's count.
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

  /** `value` with its times and team ids written as what they stand for. */
  function steady(value: unknown, teams: Map<string, string>): unknown {
    if (typeof value === "string") return teams.get(value) ?? [...teams].reduce((text, [id, name]) => text.split(id).join(name), value);
    if (Array.isArray(value)) return value.map((item) => steady(item, teams));
    if (typeof value === "object" && value !== null) {
      return Object.fromEntries(
        Object.entries(value).map(([key, field]) => [key, TIMES.has(key) && typeof field === "number" ? "<time>" : steady(field, teams)]),
      );
    }
    return value;
  }

  it("are what they were before the board's rules moved", async () => {
    deck = await startDeck(host());
    const d = deck;
    const { paneId: leadPane } = await d.agentUp();
    const teamId = d.pane(leadPane).team?.teamId ?? "";
    const implPane = await d.memberUp(teamId, "impl-1");
    const cwd = join(host().work, "two");
    mkdirSync(cwd, { recursive: true });
    const two = await d.teamUp("two", { kind: "existing", cwd });
    await d.tasksOn();
    const teams = new Map([
      [teamId, "<team-1>"],
      [two, "<team-2>"],
    ]);

    const lines: string[] = [];
    /** One call, as `who` makes it, written down with what it answered. */
    async function call(who: "lead" | "impl-1", id: string, args: RawArgs = {}): Promise<Record<string, unknown> | null> {
      const answer: Answer = await d.ask(who === "lead" ? leadPane : implPane, id, args);
      lines.push(`## ${who}: ${id} ${JSON.stringify(args)}`);
      if (!answer.ok) {
        lines.push(`refused: ${String(steady(answer.error.message, teams))}`, "");
        return null;
      }
      lines.push(JSON.stringify(steady(answer.value, teams), null, 2), "");
      return recordOf(answer.value, `${id}'s answer`);
    }

    // Made.
    await call("lead", "task.create", { title: "Write the brief", body: "Two pages.", labels: "Docs,Copy Edit", priority: "high" });
    await call("lead", "task.create", { title: "Review the brief", blockedBy: "task-1", assignee: "impl-1" });
    await call("lead", "task.create", { title: "Docs", kind: "epic" });
    const parked = await call("lead", "task.create", { title: "Index the docs", parent: "task-3", status: "backlog" });
    await call("impl-1", "task.create", { title: "Mine", assignee: "lead" });
    await call("lead", "task.create", { title: "" });
    await call("lead", "task.create", { title: "Bad label", labels: "!!!" });
    await call("lead", "task.create", { title: "Too urgent", priority: "urgent" });
    await call("lead", "task.create", { title: "Nowhere", parent: "task-1" });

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
    await call("impl-1", "task.comment", { id: "task-1", body: "On it." });
    await call("impl-1", "task.update", { id: "task-1", body: "Two pages, with figures." });
    await call("impl-1", "task.update", { id: "task-1", status: "review" });
    await call("impl-1", "task.update", { id: "task-2", status: "in-progress" });
    await call("lead", "task.brief", {});
    await call("impl-1", "task.brief", {});
    await call("lead", "task.update", { id: "task-1", status: "done" });
    await call("impl-1", "task.update", { id: "task-2", status: "in-progress" });
    await call("lead", "task.update", { id: "task-2", status: "done" });
    await call("lead", "task.update", { id: "task-3", status: "done" });
    await call("lead", "task.update", { id: "task-1" });
    await call("lead", "task.update", { id: "task-4", labels: "docs", priority: "low" });
    await call("impl-1", "task.update", { id: "task-4", assignee: "lead" });
    await call("lead", "task.duplicate", { id: "task-1" });

    // Its past.
    await call("lead", "task.history", { id: "task-1" });
    await call("lead", "task.history", { id: "task-1", kind: "comments" });
    await call("lead", "task.history", { id: "task-1", kind: "briefs" });
    await call("lead", "task.history", { id: "task-1", field: "status" });
    await call("lead", "task.history", { id: "task-1", kind: "bogus" });
    // New when the rules move: refused as a field no task has.
    await call("lead", "task.history", { id: "task-1", field: "bogus" });
    await call("lead", "task.since", { since: String(parked?.rev) });
    await call("lead", "task.since", { since: "yesterday" });
    // New when the rules move: refused as a mark past the board's count.
    await call("lead", "task.since", { since: "999999" });
    await call("lead", "task.search", { query: "brief" });
    await call("lead", "task.search", { query: "figures", status: "done" });
    await call("lead", "task.search", {});

    // Handed over.
    await call("impl-1", "task.transfer", { id: "task-4", to: "two" });
    await call("lead", "task.transfer", { id: "task-2", to: "two" });
    await call("lead", "task.transfer", { id: "task-4", to: "two" });
    await call("lead", "task.transfer", { id: "task-5", to: "nobody" });
    await call("lead", "task.get", { id: "task-4" });
    await call("lead", "task.list", { status: "todo", team: "two" });

    await expect(lines.join("\n")).toMatchFileSnapshot("./agentAnswers.golden.txt");
  });
});
