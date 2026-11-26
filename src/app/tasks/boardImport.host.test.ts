// @vitest-environment happy-dom
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { RawArgs } from "../../domain/commands";
import { startDeck, type Answer, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { recordOf, recordsOf } from "../../testing/values.test-support";

/**
 * A board file an older build left in the home, moved into the task
 * database the first time Tasks is turned on, end to end on the app
 * itself. Its tasks are read and written through the agents' commands,
 * and the app launched again finds the board where the move left it, with
 * the file not read a second time. The move stays the page's when the
 * board's rules go to its machines, so this has to pass unchanged then.
 */
describe("a board file moved into the task database, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const at = 1_700_000_000_000;

  /** A board file as a build before links wrote it: blockers on the task,
   * no uids, no brief versions. */
  function boardFile(teamId: string): string {
    const task = (id: string, fields: Record<string, unknown>) => ({
      id,
      teamId,
      title: "",
      body: "",
      status: "todo",
      priority: "normal",
      assignee: null,
      author: "lead",
      artifacts: [],
      labels: [],
      comments: [],
      log: [],
      created: at,
      updated: at,
      blockedBy: [],
      ...fields,
    });
    return JSON.stringify({
      nextId: 3,
      tasks: [
        task("task-1", {
          title: "Port the client",
          body: "Their API.",
          status: "in-progress",
          priority: "high",
          assignee: "impl-1",
          labels: ["client"],
          comments: [{ n: 1, at, from: "impl-1", body: "On it." }],
          log: [{ at, from: "impl-1", field: "status", was: "todo", now: "in-progress" }],
        }),
        task("task-2", { title: "Ship the client", blockedBy: ["task-1"] }),
      ],
    });
  }

  function answered(result: Answer): Record<string, unknown> {
    if (!result.ok) throw new Error(`refused: ${result.error.message}`);
    return recordOf(result.value, "the answer");
  }

  it("shows the file's tasks to the agents, takes a write on them, and moves the file once", async () => {
    deck = await startDeck(host());
    const { ws, paneId: leadPane } = await deck.agentUp();
    const teamId = deck.pane(leadPane).team?.teamId ?? "";
    const folder = join(host().home, "tasks", "ws", ws.id);
    mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, "board.json"), boardFile(teamId));
    await deck.tasksOn();
    const d = deck;
    const lead = (id: string, args: RawArgs) => d.ask(leadPane, id, args);

    const listed = answered(await lead("task.list", { status: "todo,in-progress" }));
    expect(listed.count).toBe(2);
    expect(recordsOf(listed.tasks, "the rows").map((row) => [row.id, row.status, row.assignee, row.blockedBy, row.issuable])).toEqual([
      ["task-1", "in-progress", "impl-1", [], false],
      ["task-2", "todo", null, ["task-1"], false],
    ]);
    const first = recordOf(answered(await lead("task.get", { id: "task-1" })).task, "task-1");
    expect(first).toMatchObject({ title: "Port the client", body: "Their API.", labels: ["client"], unblocks: ["task-2"] });
    expect(first.comments).toEqual([{ n: 1, at, from: "impl-1", body: "On it." }]);

    // A write lands on the moved board, and the next key follows the file's.
    expect(answered(await lead("task.comment", { id: "task-2", body: "After the port." }))).toMatchObject({ id: "task-2", n: 1, saved: true });
    expect(answered(await lead("task.create", { title: "Announce the client" }))).toMatchObject({ id: "task-3", saved: true });
    expect(existsSync(join(folder, "board.json"))).toBe(false);
    expect(existsSync(join(folder, "board.pre-db.json"))).toBe(true);

    // Launched again: the board as the move and the writes left it, the
    // file's copy not read in again.
    d.dispose();
    deck = null;
    await host().relaunch("quit");
    deck = await startDeck(host());
    await deck.tasksOn();
    await deck.upAndBound(leadPane);
    const again = deck;
    const relisted = answered(await again.ask(leadPane, "task.list", { status: "todo,in-progress" }));
    expect(recordsOf(relisted.tasks, "the rows").map((row) => row.id)).toEqual(["task-1", "task-2", "task-3"]);
    const second = recordOf(answered(await again.ask(leadPane, "task.get", { id: "task-2" })).task, "task-2");
    expect(second).toMatchObject({ blockedBy: ["task-1"], comments: [expect.objectContaining({ from: "lead", body: "After the port." })] });
  });
});
