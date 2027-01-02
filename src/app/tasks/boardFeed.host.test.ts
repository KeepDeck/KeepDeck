// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { WriteSource } from "../../domain/lifecycle";
import type { Asker } from "../../ipc/generated/shell/Asker";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import { tasksIntent, tasksOpen } from "../../ipc/tasks";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost, type Host } from "../../testing/host/host";
import { heldBoard, type BoardView } from "../../presentation/tasks/boardView";
import type { BoardFeed } from "./boardFeed";

/**
 * The person's path through the boards' machines, end to end on the app
 * itself. The page's own feed — the runtime's — is shown a project, as
 * the dialog shows it. The person asks the board through `tasks_intent`,
 * an agent writes through it too, and the app is launched again. After each
 * step, the page's feed holds what a new page life is shown: the page
 * reloaded, which subscribes anew and takes the one channel over.
 */
describe("the boards' feed, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The page's feed, shown `project` as a surface shows it. */
  function shownTo(page: Deck, project: string): BoardFeed {
    const feed = page.runtime.tasks.feed;
    feed.watch(project);
    return feed;
  }

  /** What a view shows, whatever state version it was published at. */
  const shown = (view: BoardView | null) => view && { project: view.project, life: view.life, stage: view.stage };

  /** The page's view once `ok` holds of it, against what the page is shown
   * once it is reloaded — the page from here. */
  async function reloaded(h: Host, project: string, page: Deck, label: string, ok: (view: BoardView | null) => boolean): Promise<Deck> {
    const feed = shownTo(page, project);
    await h.until(label, () => ok(feed.view(project)));
    const held = feed.view(project);
    await page.deckSaved();
    page.dispose();
    const next = await startDeck(h);
    const fresh = shownTo(next, project);
    await h.until(`a reloaded page is shown it: ${label}`, () => ok(fresh.view(project)));
    expect(shown(fresh.view(project)), label).toEqual(shown(held));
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

  it("holds on the page's own feed what a reloaded page is shown, through the person's and an agent's writes and a relaunch", async () => {
    deck = await startDeck(host());
    const { project, paneId: lead } = await deck.agentUp();
    const teamId = deck.pane(lead).team.teamId;
    deck = await reloaded(host(), project.id, page(), "the board held, empty", (view) => heldBoard(view) !== null);
    expect(tasks(page().runtime.tasks.feed.view(project.id))).toEqual([]);

    // The person makes a task.
    const person: WriteSource = { project: project.id };
    const user: Asker = { kind: "user" };
    const make: Op = { kind: "create", task: { teamId, title: "Write the brief" }, uid: "uid-brief" };
    applied(await tasksIntent(person, user, [], make));
    deck = await reloaded(host(), project.id, page(), "the person's task, saved", (view) => tasks(view).length === 1 && saved(view));
    const [made] = tasks(page().runtime.tasks.feed.view(project.id));
    expect(made.head).toMatchObject({ uid: "uid-brief", title: "Write the brief", teamId });

    // The team's lead comments on it, from its pane.
    const agent: WriteSource = { project: project.id, team: teamId, pane: lead };
    const held = deck.pane(lead).team;
    const leads: Asker = { kind: "agent", seat: { address: held.role, roleId: held.roleId }, teamId };
    const comment: Op = { kind: "change", id: made.head.id, changes: [{ kind: "comment", body: "On it." }] };
    applied(await tasksIntent(agent, leads, ["lead"], comment));
    deck = await reloaded(host(), project.id, page(), "the agent's comment, saved", (view) => tasks(view)[0]?.head.updated !== made.head.updated && saved(view));
    expect(page().runtime.tasks.feed.store()).toEqual({ kind: "ready" });

    // The app launched again: a new page is shown the board as it was left.
    page().dispose();
    deck = null;
    await host().relaunch("quit");
    deck = await startDeck(host());
    const relaunched = shownTo(deck, project.id);
    await host().until("the board after the relaunch", () => tasks(relaunched.view(project.id)).length === 1);
    expect(tasks(relaunched.view(project.id))[0]?.head).toMatchObject({ uid: "uid-brief", title: "Write the brief" });
  });

  it("closes a project with a board: the lifecycle's forget of its board is carried in Rust, and the close settles", async () => {
    deck = await startDeck(host());
    const { project, paneId } = await deck.agentUp();
    const teamId = deck.pane(paneId).team.teamId;
    const feed = shownTo(page(), project.id);
    const make: Op = { kind: "create", task: { teamId, title: "Left on the board" }, uid: "uid-left" };
    applied(await tasksIntent({ project: project.id }, { kind: "user" }, [], make));
    await host().until("the task saved on the board", () => tasks(feed.view(project.id)).length === 1 && saved(feed.view(project.id)));

    const consent = await page().consentFor({ kind: "closeProject", project: project.id, consent: { stops: [], folders: [], tickets: [] } });
    const mark = host().tape.length;
    expect((await page().runtime.orchestrator.close({ kind: "project", project, consent })).kind).toBe("accepted");
    // The close is over only once the board's rows are gone: the lifecycle
    // owes nothing of it, and its journal holds no step of it.
    await host().until("the project gone", () => page().runtime.deckStore.getSnapshot().projects.length === 0 && page().slot(paneId) === "none");
    await host().until("the close is over", () => page().over(mark));
    // Its board is gone with it: the page is shown none, and none opens.
    await host().until("its board's life gone", () => feed.view(project.id) === null);
    await expect(tasksOpen(project.id)).rejects.toMatchObject({ kind: "refused" });
  });
});
