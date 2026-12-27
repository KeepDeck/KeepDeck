// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { RawArgs } from "../../domain/commands";
import type { Shape } from "../../ipc/generated/roles/Shape";
import { rolesChange } from "../../ipc/roles";
import { tasksSearch } from "../../ipc/tasks";
import { useHost } from "../../testing/host/host";
import { startDeck, type Answer, type Deck } from "../../testing/host/deck";
import { numberOf, recordOf, recordsOf, stringOf } from "../../testing/values.test-support";

/** Commands as one agent calls them. */
type Ask = (id: string, args: RawArgs) => Promise<Answer>;

/**
 * The project task board, end to end on the app itself: every call is an
 * agent's, sent from its pane through the deck's MCP socket to the page's
 * command registry, and the board it reads and writes is the one the app
 * keeps in its store. What a call did is read back through the board's own
 * commands, the way an agent reads it — and, once, after the app crashed
 * and came back.
 */
describe("the task board, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async () => (deck = await startDeck(host()));
  const asAgent = (d: Deck, paneId: string): Ask => (id, args) => d.ask(paneId, id, args);

  /** What a command answered, when it was carried out. */
  function answered(result: Answer): Record<string, unknown> {
    if (!result.ok) throw new Error(`refused: ${result.error.message}`);
    return recordOf(result.value, "the answer");
  }
  /** That a command was refused. */
  function refused(result: Answer): string {
    if (result.ok) throw new Error(`carried out: ${JSON.stringify(result.value)}`);
    return result.error.message;
  }
  /** Put a task on the board; its id. */
  async function create(ask: Ask, args: RawArgs): Promise<string> {
    const made = answered(await ask("task.create", args));
    expect(made.saved).toBe(true);
    return stringOf(made.id, "the new task's id");
  }
  /** One task as task.get reads it. */
  async function get(ask: Ask, id: string): Promise<Record<string, unknown>> {
    return recordOf(answered(await ask("task.get", { id })).task, `${id} as task.get reads it`);
  }
  /** A task's change log, oldest first. */
  async function log(ask: Ask, id: string, field?: string): Promise<Record<string, unknown>[]> {
    return recordsOf(answered(await ask("task.history", { id, ...(field === undefined ? {} : { field }) })).log, `${id}'s log`);
  }
  /** Move a task, as `ask`; the answer. */
  async function move(ask: Ask, id: string, status: string): Promise<Record<string, unknown>> {
    const expectedAssignmentV = numberOf((await get(ask, id)).assignmentV, "assignment version");
    const moved = answered(await ask("task.update", { id, status, expectedAssignmentV }));
    expect(moved).toMatchObject({ id, status, saved: true });
    return moved;
  }
  /** The page's own view has task `id`: what comes after is news to it. */
  async function shown(d: Deck, id: string): Promise<void> {
    const { heldBoard, taskByKey } = await import("../../presentation/tasks/boardView");
    await host().until(`the page has ${id}`, () => {
      const held = heldBoard(d.runtime.tasks.feed.view(d.workspace().id));
      return held !== null && taskByKey(held, id) !== undefined;
    });
  }
  /** Take a task through the ladder to done: its assignee works it and
   * hands it in, the lead accepts it. */
  async function finish(lead: Ask, assignee: Ask, id: string): Promise<void> {
    await move(assignee, id, "in-progress");
    await move(assignee, id, "review");
    await move(lead, id, "done");
  }

  /** A team on the root with its lead and one working role, both up and
   * bound, the board on. */
  async function team(d: Deck) {
    const { paneId: lead } = await d.agentUp();
    const teamId = d.pane(lead).team.teamId;
    const impl = await d.memberUp(teamId, "impl-1");
    return { teamId, leadPane: lead, lead: asAgent(d, lead), impl: asAgent(d, impl) };
  }

  it("task.create puts a task on the board as the lead filled it in, and task.duplicate copies it as a fresh task linked to its source", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const made = answered(await lead("task.create", { title: "Write the parser", body: "Tokens first.", assignee: "impl-1", priority: "high", labels: "parser" }));
    expect(made).toMatchObject({ status: "todo", priority: "high", assignee: "impl-1", saved: true });
    const id = stringOf(made.id, "the new task's id");
    expect(await get(lead, id)).toMatchObject({
      id,
      title: "Write the parser",
      body: "Tokens first.",
      status: "todo",
      priority: "high",
      assignee: "impl-1",
      author: "lead",
      labels: ["parser"],
      issuable: true,
      comments: [],
      copiedFrom: null,
      copies: [],
    });

    // Copied while it is worked on and discussed.
    await move(impl, id, "in-progress");
    answered(await lead("task.comment", { id, body: "Mind the tabs." }));
    const copied = answered(await lead("task.duplicate", { id }));
    expect(copied).toMatchObject({ copiedFrom: id, status: "todo", priority: "high", saved: true });
    const copy = stringOf(copied.id, "the copy's id");
    expect(copy).not.toBe(id);
    // The same work, back in todo and held by no one, its thread its own.
    expect(await get(lead, copy)).toMatchObject({ title: "Write the parser", body: "Tokens first.", status: "todo", priority: "high", labels: ["parser"], assignee: null, comments: [], copiedFrom: id });
    expect(await get(lead, id)).toMatchObject({ status: "in-progress", assignee: "impl-1", comments: [expect.objectContaining({ body: "Mind the tabs." })], copies: [copy] });
    expect(await log(lead, copy)).toContainEqual(expect.objectContaining({ field: "copiedFrom", now: id }));
    expect(await log(lead, id)).toContainEqual(expect.objectContaining({ field: "copiedTo", now: copy }));

    // A working role puts work on the board for itself or the pool, at the
    // normal priority — whom it goes to and how urgently is the lead's.
    expect(answered(await impl("task.create", { title: "Note a gap", assignee: "impl-1" }))).toMatchObject({ assignee: "impl-1", priority: "normal", saved: true });
    refused(await impl("task.create", { title: "Rush it", priority: "high" }));
    refused(await impl("task.create", { title: "For the lead", assignee: "lead" }));
    expect(answered(await lead("task.list", { status: "todo,in-progress" }))).toMatchObject({ count: 3 });
  });

  it("moves a task along its statuses: its assignee works it, the lead accepts or cancels it, and a move that is not the caller's is refused", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const id = await create(lead, { title: "Fix the loader", assignee: "impl-1" });
    expect(await move(impl, id, "in-progress")).toMatchObject({ changed: ["status"] });
    // Off the ladder even for the lead: work is accepted from review.
    refused(await lead("task.update", { id, status: "done" }));
    expect(await get(lead, id)).toMatchObject({ status: "in-progress" });
    await move(impl, id, "review");
    // Accepting it is the lead's.
    refused(await impl("task.update", { id, status: "done" }));
    expect(await get(lead, id)).toMatchObject({ status: "review" });
    await move(lead, id, "done");
    expect(await log(lead, id, "status")).toEqual([
      expect.objectContaining({ from: "impl-1", was: "todo", now: "in-progress" }),
      expect.objectContaining({ from: "impl-1", was: "in-progress", now: "review" }),
      expect.objectContaining({ from: "lead", was: "review", now: "done" }),
    ]);

    // A pool task is taken by whoever starts it.
    const pool = await create(lead, { title: "Tidy the logs" });
    const claim = await move(impl, pool, "in-progress");
    expect(claim).toMatchObject({ assignee: "impl-1", assignmentV: 1, changed: ["status", "assignee"] });

    // Another's task is not a working role's to move or take.
    const leads = await create(lead, { title: "Plan the release", assignee: "lead" });
    refused(await impl("task.update", { id: leads, status: "in-progress" }));
    refused(await impl("task.update", { id: leads, assignee: "impl-1" }));
    expect(await get(lead, leads)).toMatchObject({ status: "todo", assignee: "lead" });
    // Nor is the queue, even on its own task: how urgent, and what is dropped.
    refused(await impl("task.update", { id: pool, expectedAssignmentV: claim.assignmentV, priority: "high" }));
    refused(await impl("task.update", { id: pool, expectedAssignmentV: claim.assignmentV, status: "cancelled" }));
    expect(await get(lead, pool)).toMatchObject({ status: "in-progress", assignee: "impl-1", priority: "normal" });
    await move(lead, pool, "cancelled");
  });

  it("an agent's move is announced once, by what it was and with no dialog open", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const { getNotifications, subscribeNotifications } = await import("../notificationCenter");
    // Every entry the center ever held: a later one takes its task's slot.
    const announced = new Map<string, string>();
    const unsubscribe = subscribeNotifications(() => {
      for (const one of getNotifications()) if (one.source.type === "tasks") announced.set(one.id, one.title);
    });
    const id = await create(lead, { title: "Fix the loader", assignee: "impl-1" });
    await shown(d, id);
    await move(impl, id, "in-progress");
    await host().until("the start is announced", () => [...announced.values()].includes(`${id} moved to In progress`));
    // What comes after it, heard: the start is not said again with it.
    await move(impl, id, "review");
    await host().until("the hand-in is announced", () => [...announced.values()].includes(`${id} moved to Review`));
    unsubscribe();
    expect([...announced.values()].filter((title) => title.startsWith(`${id} moved`))).toEqual([`${id} moved to In progress`, `${id} moved to Review`]);
  });

  it("rings for what an agent blocked, keeps its hand-in as history, and says nothing of the person's own move", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const { getNotifications } = await import("../notificationCenter");
    const { tasksIntent } = await import("../../ipc/tasks");
    /** What the center holds of task `id`: each line, and whether it is unread. */
    const held = (id: string) => getNotifications().flatMap((one) => (one.source.type === "tasks" && one.source.taskId === id ? [[one.title, one.readAt === undefined]] : []));
    const stuck = await create(lead, { title: "Fix the loader", assignee: "impl-1" });
    await shown(d, stuck);
    await move(impl, stuck, "in-progress");
    await move(impl, stuck, "blocked");
    const ready = await create(lead, { title: "Write it down", assignee: "impl-1" });
    await shown(d, ready);
    await move(impl, ready, "in-progress");
    await move(impl, ready, "review");
    await host().until("the hand-in is told", () => held(ready).some(([title]) => title === `${ready} moved to Review`));
    expect(held(stuck)).toContainEqual([`${stuck} moved to Blocked`, true]);
    // The news that it was made stands beside it, unread.
    expect(held(ready)).toEqual([
      [`${ready} moved to Review`, false],
      [expect.stringContaining("put on the board"), true],
    ]);
    const before = held(ready);
    const asked = await tasksIntent({ workspace: d.workspace().id }, { kind: "user" }, ["lead", "impl-1"], { kind: "change", id: ready, changes: [{ kind: "status", to: "done" }] });
    expect(asked.kind).toBe("applied");
    // A later line heard: the person's move, told before it, would stand here.
    await move(impl, stuck, "in-progress");
    await host().until("the next move is told", () => held(stuck)[0]?.[0] === `${stuck} moved to In progress`);
    expect(held(ready)).toEqual(before);
  });

  it("runs the board by what the role on a seat grants: a working role of the user's own that grants it sets the queue, a built-in working role does not", async () => {
    // Read by the app from the role catalog, off the caller's seat — the
    // page names where the agent sits and nothing about what it may do.
    const d = await open();
    const { teamId, lead, impl } = await team(d);
    const shape: Shape = { place: { kind: "declares", standing: "reports", repeatable: true }, grants: ["manageBoard"] };
    expect(await rolesChange({ kind: "create", label: "Docs", summary: "keeps the board", core: "", details: "You KEEP the board.", shape })).toEqual({ kind: "done", id: "docs" });
    const docs = asAgent(d, await d.memberUp(teamId, "docs"));
    const id = await create(lead, { title: "Sort the queue" });
    const assigned = answered(await docs("task.update", { id, priority: "high", assignee: "impl-1" }));
    expect(assigned).toMatchObject({ priority: "high", assignee: "impl-1", saved: true });
    answered(await docs("task.brief", {}));
    refused(await impl("task.update", { id, expectedAssignmentV: assigned.assignmentV, priority: "low" }));
    refused(await impl("task.brief", {}));
    expect(await get(lead, id)).toMatchObject({ priority: "high", assignee: "impl-1" });
  });

  it("a task waits on its blockers: not issuable and not started until each is done or cancelled", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const first = await create(lead, { title: "Define the schema", assignee: "impl-1" });
    const dropped = await create(lead, { title: "Ask the vendor", assignee: "impl-1" });
    const then = await create(lead, { title: "Migrate the rows", assignee: "impl-1", blockedBy: `${first},${dropped}` });
    expect(await get(lead, then)).toMatchObject({
      issuable: false,
      blockedBy: [first, dropped],
      blockers: [
        { id: first, status: "todo" },
        { id: dropped, status: "todo" },
      ],
    });
    expect(await get(lead, first)).toMatchObject({ issuable: true, unblocks: [then] });
    const rows = recordsOf(answered(await impl("task.list", { status: "todo", assignee: "impl-1" })).tasks, "impl-1's todo");
    expect(rows.map((row) => [row.id, row.issuable])).toEqual([
      [first, true],
      [dropped, true],
      [then, false],
    ]);

    refused(await impl("task.update", { id: then, status: "in-progress" }));
    await finish(lead, impl, first);
    // One blocker still open holds it.
    refused(await impl("task.update", { id: then, status: "in-progress" }));
    expect(await get(lead, then)).toMatchObject({ status: "todo", issuable: false });
    // A cancelled one holds nothing.
    await move(lead, dropped, "cancelled");
    expect(await get(lead, then)).toMatchObject({
      issuable: true,
      blockers: [
        { id: first, status: "done" },
        { id: dropped, status: "cancelled" },
      ],
    });
    await move(impl, then, "in-progress");

    // Who waits on what is the lead's to say.
    const later = await create(lead, { title: "Report on it", assignee: "impl-1" });
    refused(await impl("task.update", { id: later, expectedBlockers: "", blockedBy: then }));
    expect(answered(await lead("task.update", { id: later, expectedBlockers: "", blockedBy: then }))).toMatchObject({ changed: ["blockedBy"], saved: true });
    expect(await get(lead, later)).toMatchObject({ blockedBy: [then], issuable: false });
  });

  it("creates a blocker and its link together, protecting both the assignment and the original blockers", async () => {
    const d = await open();
    const { lead } = await team(d);
    const id = await create(lead, { title: "Publish" });
    const assigned = answered(await lead("task.update", { id, assignee: "impl-1", expectedAssignmentV: 0 }));
    const first = { title: "Sign", blocks: id };
    refused(await lead("task.create", { ...first, blocksAssignmentV: 0 }));
    expect(answered(await lead("task.list", { status: "todo" }))).toMatchObject({ count: 1 });
    const blocker = await create(lead, { ...first, blocksAssignmentV: assigned.assignmentV });
    const clear = { id, expectedAssignmentV: assigned.assignmentV, blockedBy: "" };
    expect(refused(await lead("task.update", { ...clear, expectedBlockers: "" }))).toContain("blockers changed");
    expect(await get(lead, id)).toMatchObject({ blockedBy: [blocker] });
    answered(await lead("task.update", { ...clear, expectedBlockers: blocker }));
    expect(await get(lead, id)).toMatchObject({ blockedBy: [] });
  });

  it("an epic counts its tasks' progress, and closes only once every task under it is closed", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const epic = await create(lead, { title: "Ship the importer", kind: "epic" });
    const one = await create(lead, { title: "Read the files", parent: epic, assignee: "impl-1" });
    const two = await create(lead, { title: "Write the rows", parent: epic });
    expect(await get(lead, epic)).toMatchObject({ subtasks: { done: 0, open: 2, cancelled: 0 } });
    expect(await get(lead, one)).toMatchObject({ parent: { id: epic, title: "Ship the importer" } });
    const under = recordsOf(answered(await lead("task.list", { status: "todo", parent: epic })).tasks, "the epic's tasks");
    expect(under.map((row) => [row.id, row.parent])).toEqual([
      [one, epic],
      [two, epic],
    ]);
    const epics = recordsOf(answered(await lead("task.list", { status: "todo", kind: "epic" })).tasks, "the epics");
    expect(epics).toEqual([expect.objectContaining({ id: epic, subtasks: { done: 0, open: 2, cancelled: 0 } })]);

    // Work begun under it puts it in progress, and holds it there.
    await move(impl, one, "in-progress");
    expect(await get(lead, epic)).toMatchObject({ status: "in-progress", assignee: null });
    expect(await log(lead, epic)).toContainEqual(expect.objectContaining({ from: "impl-1", field: "status", was: "todo", now: "in-progress" }));
    refused(await lead("task.update", { id: epic, status: "todo" }));
    await move(lead, one, "todo");
    expect(await get(lead, epic)).toMatchObject({ status: "in-progress" });
    await move(lead, epic, "todo");

    await move(lead, epic, "review");
    // Open work under it holds it open.
    refused(await lead("task.update", { id: epic, status: "done" }));
    await finish(lead, impl, one);
    expect(await get(lead, epic)).toMatchObject({ status: "review", subtasks: { done: 1, open: 1, cancelled: 0 } });
    refused(await lead("task.update", { id: epic, status: "done" }));
    await move(lead, two, "cancelled");
    await move(lead, epic, "done");
    expect(await get(lead, epic)).toMatchObject({ status: "done", subtasks: { done: 1, open: 0, cancelled: 1 } });

    // A closed epic holds no open work: its task reopens after it does.
    refused(await lead("task.update", { id: two, status: "todo" }));
    refused(await lead("task.create", { title: "One more", parent: epic }));
    await move(lead, epic, "todo");
    await move(lead, two, "todo");
    expect(await get(lead, epic)).toMatchObject({ subtasks: { done: 1, open: 1, cancelled: 0 } });
  });

  it("delegates directly to a team pool and leaves that team in control of its roles", async () => {
    const d = await open();
    const { teamId, lead, impl } = await team(d);
    const cwd = join(host().work, "boot");
    mkdirSync(cwd);
    const boot = await d.teamUp("boot", { kind: "existing", cwd });
    const theirs = asAgent(d, await d.memberUp(boot, "lead"));

    const parent = await create(lead, { title: "Boot the kernel" });
    const handoff = { title: "Log the handoff", to: boot, parent };
    refused(await impl("task.create", handoff));
    refused(await lead("task.create", { ...handoff, assignee: "lead" }));
    const first = answered(await lead("task.create", handoff));
    expect(first).toMatchObject({ teamId: boot, assignee: null, assignmentV: 0 });
    expect(await get(theirs, String(first.id))).toMatchObject({ parent: { id: parent }, authorTeamId: teamId });
    const assigned = answered(await theirs("task.update", { id: first.id, expectedAssignmentV: 0, assignee: "lead" }));
    expect(assigned).toMatchObject({ assignee: "lead", assignmentV: 1 });

    const id = await create(lead, { title: "Capture UART", assignee: "impl-1", parent });
    await move(impl, id, "in-progress");
    const send = { id, to: boot, expectedAssignmentV: 0 };
    refused(await impl("task.transfer", send));
    refused(await lead("task.transfer", { ...send, to: "boot" }));
    refused(await lead("task.transfer", { id, to: boot }));
    expect(answered(await lead("task.transfer", send))).toMatchObject({
      id, teamId: boot, assignee: null, assignmentV: 1, status: "in-progress", saved: true,
    });
    refused(await lead("task.update", { id, expectedAssignmentV: 1, priority: "low" }));
    refused(await lead("task.transfer", { id, expectedAssignmentV: 1, to: teamId }));
    expect(await log(theirs, id, "team")).toEqual([expect.objectContaining({ was: teamId, now: boot })]);
    expect(await get(theirs, id)).toMatchObject({ parent: { id: parent }, teamId: boot, assignee: null });
  });

  it("lets another team take a released task without losing work or links", async () => {
    const d = await open();
    const { teamId, lead, impl } = await team(d);
    const cwd = join(host().work, "two");
    mkdirSync(cwd, { recursive: true });
    const two = await d.teamUp("two", { kind: "existing", cwd });
    const theirs = asAgent(d, await d.memberUp(two, "lead"));

    const parent = await create(lead, { title: "Ship the app" });
    const id = await create(lead, { title: "Port the client", parent, assignee: "impl-1" });
    await move(impl, id, "in-progress");
    const mark = answered(await lead("task.comment", { id, body: "Their API." }));
    const snapshot = answered(await lead("task.list", { status: "in-progress", scope: "project" }));
    const cursor = stringOf(snapshot.cursor, "project cursor");
    expect(refused(await lead("task.since", { since: cursor }))).toContain("task.list again with the same scope");
    expect(refused(await lead("task.since", { since: "board/invalid" }))).toContain("task.list again with the same scope");
    const release = { id, to: "project", expectedAssignmentV: mark.assignmentV };
    refused(await impl("task.transfer", release));
    const free = answered(await lead("task.transfer", release));
    expect(free).toMatchObject({ id, teamId: null, assignmentV: 1, assignee: null, status: "in-progress", saved: true });
    expect(answered(await lead("task.list", { status: "in-progress", parent }))).toMatchObject({ count: 0 });
    expect(answered(await theirs("task.search", { query: "client" }))).toMatchObject({
      hits: [{ id, teamId: null, assignmentV: free.assignmentV, issuable: false }],
    });
    const take = { id, to: two, expectedAssignmentV: free.assignmentV };
    refused(await lead("task.transfer", take));
    expect(answered(await theirs("task.transfer", take))).toMatchObject({ id, teamId: two, assignmentV: 2, saved: true });
    expect(refused(await lead("task.transfer", { ...take, to: teamId }))).toContain(two);
    expect(await get(lead, id)).toMatchObject({
      teamId: two, status: "in-progress", parent: { id: parent }, assignee: null,
      comments: [expect.objectContaining({ from: "lead", authorTeamId: teamId, body: "Their API." })],
    });
    expect(answered(await lead("task.list", { status: "in-progress", parent, scope: "project" }))).toMatchObject({
      tasks: [{ id, teamId: two, issuable: false }],
    });
    expect(answered(await lead("task.since", { since: String(mark.rev) }))).toMatchObject({
      tasks: [{ id, changed: { transitions: [{ fromTeamId: teamId, toTeamId: null }] } }],
    });
    const changes = answered(await lead("task.since", { scope: "project", since: cursor }));
    expect(changes).toMatchObject({
      tasks: [{ id, changed: { transitions: [{ fromTeamId: teamId, toTeamId: null }, { fromTeamId: null, toTeamId: two }] } }],
    });
    expect(answered(await lead("task.since", { scope: "project", since: changes.cursor }))).toMatchObject({ count: 0, rev: changes.rev });
    expect(await log(lead, id, "team")).toEqual([
      expect.objectContaining({ was: teamId, now: null }),
      expect.objectContaining({ was: null, now: two }),
    ]);
    refused(await theirs("task.comment", { id, body: "Missing version" }));
    expect(answered(await theirs("task.comment", { id, body: "Taken", expectedAssignmentV: 2 }))).toMatchObject({ n: 2 });
  });

  it("work is handed in with its comment in one call, read from there on, and a list's filter naming nobody is refused", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const id = await create(lead, { title: "Profile the startup", assignee: "impl-1" });
    await move(impl, id, "in-progress");
    expect(answered(await impl("task.update", { id, comment: "Halfway." }))).toMatchObject({ changed: [], comment: 1, status: "in-progress" });
    // Refused whole: the comment is not left behind.
    refused(await impl("task.update", { id, status: "done", comment: "Done." }));
    expect(answered(await impl("task.update", { id, status: "review", comment: "Ready." }))).toMatchObject({ changed: ["status"], comment: 2, status: "review" });
    const read = answered(await lead("task.history", { id, kind: "comments", after: 1 }));
    expect(read).toMatchObject({ comments: [{ n: 2, from: "impl-1", body: "Ready." }], more: { comments: 2 } });
    expect(recordsOf(read.comments, "the comments")).toHaveLength(1);

    expect(answered(await lead("task.list", { status: "review", assignee: "impl-1" }))).toMatchObject({ count: 1 });
    expect(refused(await lead("task.list", { status: "review", assignee: "impl-9" }))).toContain('no "impl-9" on this team');
    expect(answered(await lead("task.list", { status: "review", parent: id }))).toMatchObject({ count: 0 });
  });

  it("a task keeps its thread and its past: comments in order, every change in its log, each brief it had, and what changed since a mark", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const id = await create(lead, { title: "Profile the startup", body: "Measure it.", assignee: "impl-1" });
    const other = await create(lead, { title: "Something else" });
    const mark = answered(await lead("task.get", { id: other })).rev;

    expect(answered(await impl("task.comment", { id, body: "The tokenizer dominates." }))).toMatchObject({ id, n: 1, saved: true });
    expect(answered(await lead("task.comment", { id, body: "Cache it." }))).toMatchObject({ id, n: 2, saved: true });
    expect(answered(await lead("task.update", { id, body: "Measure it, then cache the tokens." }))).toMatchObject({ changed: ["body"], saved: true });
    await move(impl, id, "in-progress");

    expect(await get(lead, id)).toMatchObject({
      body: "Measure it, then cache the tokens.",
      bodyV: 2,
      comments: [
        expect.objectContaining({ n: 1, from: "impl-1", body: "The tokenizer dominates." }),
        expect.objectContaining({ n: 2, from: "lead", body: "Cache it." }),
      ],
      more: { comments: 2, history: 2, briefVersions: 1 },
    });
    expect(await log(lead, id)).toEqual([
      expect.objectContaining({ from: "lead", field: "body", was: "1", now: "2" }),
      expect.objectContaining({ from: "impl-1", field: "status", was: "todo", now: "in-progress" }),
    ]);
    expect(answered(await lead("task.history", { id, kind: "briefs" }))).toMatchObject({ current: 2, briefs: [{ v: 1, body: "Measure it." }] });

    // What changed since the mark: this task, and nothing else.
    const since = recordsOf(answered(await lead("task.since", { since: String(mark) })).tasks, "what changed");
    expect(since).toEqual([expect.objectContaining({ id, changed: expect.objectContaining({ comments: 2 }) })]);
    // The time an answer gives is a mark too, and holds the task it is of.
    const { updated } = await get(lead, id);
    const from = recordsOf(answered(await lead("task.since", { since: String(updated) })).tasks, "what changed since its time");
    expect(from.map((task) => task.id)).toContain(id);
    // Found by the words of its thread.
    const hits = recordsOf(answered(await lead("task.search", { query: "tokenizer" })).hits, "the hits");
    expect(hits).toEqual([expect.objectContaining({ id, matched: "comment 1" })]);

    // Closed, its thread is read from its history.
    await move(impl, id, "review");
    await move(lead, id, "done");
    expect(await get(lead, id)).not.toHaveProperty("comments");
    expect(recordsOf(answered(await lead("task.history", { id, kind: "comments" })).comments, "its comments").map((comment) => comment.n)).toEqual([1, 2]);
  });

  it("a person's search finds every team's tasks, the closed ones too, and a number is its task", async () => {
    const d = await open();
    const { lead, impl } = await team(d);
    const cwd = join(host().work, "two");
    mkdirSync(cwd, { recursive: true });
    const two = await d.teamUp("two", { kind: "existing", cwd });
    const theirs = asAgent(d, await d.memberUp(two, "lead"));
    const closed = await create(lead, { title: "Write the parser", body: "Tokens first.", assignee: "impl-1" });
    await finish(lead, impl, closed);
    const other = await create(theirs, { title: "Ship it", body: "Once the parser is in." });
    answered(await theirs("task.comment", { id: other, body: "The parser is late." }));

    const search = async (query: string) => (await tasksSearch(d.workspace().id, query)).answer;
    const found = await search("pars");
    expect(found.more).toBe(false);
    expect(found.hits.map((hit) => hit.id).sort()).toEqual([closed, other].sort());
    expect(found.hits.find((hit) => hit.id === closed)).toEqual({
      id: closed,
      number: false,
      title: [
        { text: "Write the ", hit: false },
        { text: "parser", hit: true },
      ],
      snippet: null,
    });
    expect(found.hits.find((hit) => hit.id === other)).toMatchObject({ title: [], snippet: { pieces: expect.arrayContaining([{ text: "parser", hit: true }]) } });
    for (const query of [closed, closed.slice("task-".length)]) {
      expect((await search(query)).hits[0]).toMatchObject({ id: closed, number: true });
    }
  });

  it("what a command answered as saved is on disk: the board is all there after the app crashes and comes back", async () => {
    const first = await open();
    const { leadPane, lead, impl } = await team(first);
    const epic = await create(lead, { title: "Ship the importer", kind: "epic" });
    const work = await create(lead, { title: "Read the files", parent: epic, assignee: "impl-1", labels: "io" });
    const waits = await create(lead, { title: "Write the rows", parent: epic, blockedBy: work });
    await move(impl, work, "in-progress");
    expect(answered(await impl("task.comment", { id: work, body: "Halfway." }))).toMatchObject({ saved: true });
    const before = {
      epic: await get(lead, epic),
      work: await get(lead, work),
      waits: await get(lead, waits),
    };
    expect(before.epic).toMatchObject({ status: "in-progress" });
    // The deck the next launch boots from — its panes — is on disk.
    await first.deckSaved();
    // The last write, and the crash the moment it is answered as saved.
    const last = await create(lead, { title: "The last word", assignee: "impl-1" });
    first.dispose();
    deck = null;
    await host().relaunch("crash");

    const d = await open();
    await d.upAndBound(leadPane);
    const again = asAgent(d, leadPane);
    expect(await get(again, last)).toMatchObject({ title: "The last word", assignee: "impl-1", status: "todo" });
    // Read back whole, its times and counts included: nothing changed it since.
    expect(await get(again, epic)).toEqual(before.epic);
    expect(await get(again, work)).toEqual(before.work);
    expect(await get(again, waits)).toEqual(before.waits);
    expect(await log(again, work)).toContainEqual(expect.objectContaining({ from: "impl-1", field: "status", now: "in-progress" }));
    // A key is never minted twice.
    const next = await create(again, { title: "After the crash" });
    expect([epic, work, waits, last]).not.toContain(next);
  });
});
