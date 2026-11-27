// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { WriteSource } from "../../domain/lifecycle";
import type { Actor } from "../../ipc/generated/tasks/Actor";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import { tasksIntent, tasksOpen, tasksSubscribe } from "../../ipc/tasks";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost, type Host } from "../../testing/host/host";
import { heldBoard, type BoardView } from "../../presentation/tasks/boardView";
import { createBoardFeed, type BoardFeed } from "./boardFeed";

/**
 * The person's path through the boards' machines, end to end on the app
 * itself. A page's feed is subscribed on the host and shown a workspace.
 * The person asks the board through `tasks_intent`, an agent writes through
 * it too, the boards are turned off and on, and the app is launched again.
 * After each step, the feed holds what a page subscribing then is shown.
 * Nothing here goes through the page's own board owner, which still holds
 * the board until the switch.
 *
 * The feeds here are the test's own: before the switch nothing of the page
 * subscribes, so the test's feed is the page's. A fresh subscription takes
 * the one channel over, so it cannot stand beside a live page's feed. At
 * the switch, the runtime's feed is the one carried through these steps,
 * and each fresh page is a new page life.
 */
describe("the boards' feed, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  interface Fed {
    feed: BoardFeed;
    warn: ReturnType<typeof vi.fn>;
  }

  /** A page's feed subscribed now, shown `ws`, with the boards on. */
  async function subscribedTo(ws: string): Promise<Fed> {
    const warn = vi.fn();
    const feed = createBoardFeed({ subscribe: tasksSubscribe, open: tasksOpen, warn });
    await feed.start();
    feed.watch(ws);
    feed.switched(true);
    return { feed, warn };
  }

  /** What a view shows, whatever state version it was published at. */
  const shown = (view: BoardView | null) => view && { ws: view.ws, life: view.life, stage: view.stage };

  /** The feed's view once `ok` holds of it, against what a page that
   * subscribes then is shown. The fresh page takes the channel over, so it
   * is the feed from here. */
  async function fresh(h: Host, ws: string, { feed, warn }: Fed, label: string, ok: (view: BoardView | null) => boolean): Promise<Fed> {
    await h.until(label, () => ok(feed.view(ws)));
    const held = feed.view(ws);
    const next = await subscribedTo(ws);
    await h.until(`a fresh page is shown it: ${label}`, () => ok(next.feed.view(ws)));
    expect(shown(next.feed.view(ws)), label).toEqual(shown(held));
    expect(warn).not.toHaveBeenCalled();
    return next;
  }

  const tasks = (view: BoardView | null) => Object.values(heldBoard(view)?.tasks ?? {});
  const saved = (view: BoardView | null) => heldBoard(view)?.saving.kind === "saved";

  function applied(asked: Asked): void {
    if (asked.kind !== "applied") throw new Error(`not applied: ${JSON.stringify(asked)}`);
    expect(asked.unsaved).toBeNull();
  }

  it("holds what a fresh page is shown through the person's and an agent's writes, a turn-off and on, and a relaunch", async () => {
    deck = await startDeck(host());
    const { ws, paneId: lead } = await deck.agentUp();
    const teamId = deck.pane(lead).team?.teamId ?? "";
    await deck.tasksOn();
    let fed = await subscribedTo(ws.id);
    fed = await fresh(host(), ws.id, fed, "the board held, empty", (view) => heldBoard(view) !== null);
    expect(tasks(fed.feed.view(ws.id))).toEqual([]);

    // The person makes a task.
    const person: WriteSource = { workspace: ws.id };
    const user: Actor = { kind: "user" };
    const make: Op = { kind: "create", task: { teamId, title: "Write the brief" }, uid: "uid-brief" };
    applied(await tasksIntent(person, user, [], make));
    fed = await fresh(host(), ws.id, fed, "the person's task, saved", (view) => tasks(view).length === 1 && saved(view));
    const [made] = tasks(fed.feed.view(ws.id));
    expect(made.head).toMatchObject({ uid: "uid-brief", title: "Write the brief", teamId });

    // The team's lead comments on it, from its pane.
    const agent: WriteSource = { workspace: ws.id, team: teamId, pane: lead };
    const leads: Actor = { kind: "agent", pane: lead, role: "lead", standing: "leads", teamId };
    const comment: Op = { kind: "change", id: made.head.id, changes: [{ kind: "comment", body: "On it." }] };
    applied(await tasksIntent(agent, leads, ["lead"], comment));
    fed = await fresh(host(), ws.id, fed, "the agent's comment, saved", (view) => tasks(view)[0]?.head.updated !== made.head.updated && saved(view));
    const life = fed.feed.view(ws.id)?.life;
    if (life === undefined) throw new Error("the board held, in a life");

    // The boards turned off: the view retires, and its life is gone.
    const retiring: string[] = [];
    fed.feed.subscribe(() => {
      const stage = fed.feed.view(ws.id)?.stage.kind;
      if (stage) retiring.push(stage);
    });
    deck.updateSettings({ tasks: false });
    await host().until("the board's life gone", () => fed.feed.view(ws.id) === null);
    expect(retiring).toContain("retiring");
    fed.feed.switched(false);
    // While they are off, no board is opened for a page: the door says so.
    await expect(tasksOpen(ws.id)).rejects.toEqual({ kind: "off" });
    expect(fed.feed.view(ws.id)).toBeNull();

    // On again: the board opens in a life of its own, holding what was written.
    await deck.tasksOn();
    fed.feed.switched(true);
    fed = await fresh(host(), ws.id, fed, "the board held again", (view) => tasks(view).length === 1);
    expect(fed.feed.view(ws.id)?.life).toBeGreaterThan(life);
    expect(fed.feed.store()).toEqual({ kind: "ready", writable: "writable" });

    // The app launched again: a new page is shown the board as it was left.
    deck.dispose();
    deck = null;
    await host().relaunch("quit");
    deck = await startDeck(host());
    await deck.tasksOn();
    fed = await subscribedTo(ws.id);
    fed = await fresh(host(), ws.id, fed, "the board after the relaunch", (view) => tasks(view).length === 1);
    expect(tasks(fed.feed.view(ws.id))[0]?.head).toMatchObject({ uid: "uid-brief", title: "Write the brief" });
  });
});
