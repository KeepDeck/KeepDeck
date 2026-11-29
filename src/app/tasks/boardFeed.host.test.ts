// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { WriteSource } from "../../domain/lifecycle";
import type { BoardAsker } from "../../ipc/generated/shell/BoardAsker";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import { tasksIntent, tasksOpen } from "../../ipc/tasks";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost, type Host } from "../../testing/host/host";
import { heldBoard, type BoardView } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

/**
 * The person's path through the boards' machines, end to end on the app
 * itself. The page's own feed — the runtime's — is shown a workspace, as
 * the dialog shows it. The person asks the board through `tasks_intent`,
 * an agent writes through it too, the boards are turned off and on, and
 * the app is launched again. After each step, the page's feed holds what a
 * new page life is shown: the page reloaded, which subscribes anew and
 * takes the one channel over.
 */
describe("the boards' feed, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The page's feed, shown `ws` as a surface shows it. */
  function shownTo(page: Deck, ws: string): BoardFeed {
    const feed = page.runtime.tasks.feed;
    feed.watch(ws);
    return feed;
  }

  /** What a view shows, whatever state version it was published at. */
  const shown = (view: BoardView | null) => view && { ws: view.ws, life: view.life, stage: view.stage };

  /** The page's view once `ok` holds of it, against what the page is shown
   * once it is reloaded — the page from here. */
  async function reloaded(h: Host, ws: string, page: Deck, label: string, ok: (view: BoardView | null) => boolean): Promise<Deck> {
    const feed = shownTo(page, ws);
    await h.until(label, () => ok(feed.view(ws)));
    const held = feed.view(ws);
    await page.deckSaved();
    page.dispose();
    const next = await startDeck(h);
    const fresh = shownTo(next, ws);
    await h.until(`a reloaded page is shown it: ${label}`, () => ok(fresh.view(ws)));
    expect(shown(fresh.view(ws)), label).toEqual(shown(held));
    return next;
  }

  /** The page's deck: there is one while a test runs. */
  const page = (): Deck => {
    if (deck === null) throw new Error("no page is up");
    return deck;
  };

  const tasks = (view: BoardView | null) => Object.values(heldBoard(view)?.tasks ?? {});
  const saved = (view: BoardView | null) => heldBoard(view)?.saving.kind === "saved";

  function applied(asked: Asked): void {
    if (asked.kind !== "applied") throw new Error(`not applied: ${JSON.stringify(asked)}`);
    expect(asked.unsaved).toBeNull();
  }

  it("holds on the page's own feed what a reloaded page is shown, through the person's and an agent's writes, a turn-off and on, and a relaunch", async () => {
    deck = await startDeck(host());
    const { ws, paneId: lead } = await deck.agentUp();
    const teamId = deck.pane(lead).team.teamId;
    await deck.tasksOn();
    expect(page().runtime.tasks.feed.on()).toBe(true);
    deck = await reloaded(host(), ws.id, page(), "the board held, empty", (view) => heldBoard(view) !== null);
    expect(tasks(page().runtime.tasks.feed.view(ws.id))).toEqual([]);

    // The person makes a task.
    const person: WriteSource = { workspace: ws.id };
    const user: BoardAsker = { kind: "user" };
    const make: Op = { kind: "create", task: { teamId, title: "Write the brief" }, uid: "uid-brief" };
    applied(await tasksIntent(person, user, [], make));
    deck = await reloaded(host(), ws.id, page(), "the person's task, saved", (view) => tasks(view).length === 1 && saved(view));
    const [made] = tasks(page().runtime.tasks.feed.view(ws.id));
    expect(made.head).toMatchObject({ uid: "uid-brief", title: "Write the brief", teamId });

    // The team's lead comments on it, from its pane.
    const agent: WriteSource = { workspace: ws.id, team: teamId, pane: lead };
    const held = deck.pane(lead).team;
    const leads: BoardAsker = { kind: "agent", seat: { address: held.role, roleId: held.roleId }, teamId };
    const comment: Op = { kind: "change", id: made.head.id, changes: [{ kind: "comment", body: "On it." }] };
    applied(await tasksIntent(agent, leads, ["lead"], comment));
    deck = await reloaded(host(), ws.id, page(), "the agent's comment, saved", (view) => tasks(view)[0]?.head.updated !== made.head.updated && saved(view));
    const feed = shownTo(page(), ws.id);
    const life = feed.view(ws.id)?.life;
    if (life === undefined) throw new Error("the board held, in a life");

    // The boards turned off: the view retires, its life is gone, and the
    // page's feed goes off once the boards have let go.
    const retiring: string[] = [];
    feed.subscribe(() => {
      const stage = feed.view(ws.id)?.stage.kind;
      if (stage) retiring.push(stage);
    });
    page().updateSettings({ tasks: false });
    await host().until("the board's life gone", () => feed.view(ws.id) === null);
    await host().until("the page's feed off", () => !feed.on());
    expect(retiring).toContain("retiring");
    // While they are off, no board is opened for a page: the door says so.
    await expect(tasksOpen(ws.id)).rejects.toEqual({ kind: "off" });
    expect(feed.view(ws.id)).toBeNull();

    // On again: the board opens in a life of its own, holding what was written.
    await page().tasksOn();
    deck = await reloaded(host(), ws.id, page(), "the board held again", (view) => tasks(view).length === 1);
    expect(page().runtime.tasks.feed.view(ws.id)?.life).toBeGreaterThan(life);
    expect(page().runtime.tasks.feed.store()).toEqual({ kind: "ready" });

    // The app launched again: a new page is shown the board as it was left.
    page().dispose();
    deck = null;
    await host().relaunch("quit");
    deck = await startDeck(host());
    await deck.tasksOn();
    const relaunched = shownTo(deck, ws.id);
    await host().until("the board after the relaunch", () => tasks(relaunched.view(ws.id)).length === 1);
    expect(tasks(relaunched.view(ws.id))[0]?.head).toMatchObject({ uid: "uid-brief", title: "Write the brief" });
  });

  it("closes a workspace with Tasks on: the lifecycle's forget of its board is carried in Rust, and the close settles", async () => {
    deck = await startDeck(host());
    const { ws, paneId } = await deck.agentUp();
    const teamId = deck.pane(paneId).team.teamId;
    await deck.tasksOn();
    const feed = shownTo(page(), ws.id);
    const make: Op = { kind: "create", task: { teamId, title: "Left on the board" }, uid: "uid-left" };
    applied(await tasksIntent({ workspace: ws.id }, { kind: "user" }, [], make));
    await host().until("the task saved on the board", () => tasks(feed.view(ws.id)).length === 1 && saved(feed.view(ws.id)));

    const consent = await page().consentFor({ kind: "closeWorkspace", workspace: ws.id, consent: { stops: [], folders: [], tickets: [] } });
    expect((await page().runtime.orchestrator.close({ kind: "workspace", workspace: ws, consent })).kind).toBe("accepted");
    // The close settles only once the board's rows are gone: the lifecycle
    // has nothing left owed, and its journal holds no step of it.
    await host().until("the workspace gone", () => page().runtime.deckStore.getSnapshot().workspaces.length === 0 && page().slot(paneId) === "none");
    await host().until("the close settled", () => page().settled() && host().journalEmpty());
    // Its board is gone with it: the page is shown none, and none opens.
    await host().until("its board's life gone", () => feed.view(ws.id) === null);
    await expect(tasksOpen(ws.id)).rejects.toMatchObject({ kind: "refused" });
  });
});
