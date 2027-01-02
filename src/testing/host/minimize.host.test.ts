// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { ProjectRef } from "../../domain/projectInstance";
import type { StageFrame } from "../../presentation/stage/frameKey";
import { paneHotkeyTarget } from "../../presentation/stage/hotkeyTargets";
import { startDeck, type Deck } from "./deck";
import { useHost } from "./host";

/**
 * Minimizing an agent, end to end on the app itself: the stage's one door
 * minimizes a member — the deck written once the frame of the grid without
 * it is in — and refuses the last on its grid, writing nothing and saying
 * why in the hint channel. What is waited for is the program's own word:
 * the door's outcome, the deck's snapshot, its journal flushed.
 */
describe("minimizing an agent, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const DONE = { kind: "done" };

  const viewOf = (d: Deck, project: ProjectRef) => d.runtime.deckStore.getSnapshot().viewByProject[project.id];

  /** The frame `project`'s stage shows, as the page holds it now. */
  function frameOf(d: Deck, project: ProjectRef): StageFrame | null {
    const state = d.runtime.deckStore.getSnapshot();
    const at = state.projects.find((candidate) => candidate.id === project.id);
    return at ? d.runtime.stageFrames.of(at, state.viewByProject[project.id]) : null;
  }

  const panesOf = (shown: StageFrame | null) => shown?.frame.tiles.map(({ pane }) => pane) ?? null;

  /** Wait until the deck's journal is flushed: its flush answered later is
   * a write of its own, and the deck stands still once it is. */
  const flushed = (d: Deck) =>
    host().until("the deck's journal is flushed", () => d.runtime.deckStore.getSnapshot().journal.tail.length === 0, 15_000);

  /** A team of three up and bound — its lead and two impls, in that order —
   * open on the stage, every member shown. */
  async function teamUp(d: Deck) {
    const project = await d.projectUp();
    const lead = await d.addAgent({ role: "lead" });
    await d.upAndBound(lead);
    const team = d.pane(lead).team.teamId;
    expect(await d.runtime.stageActions.enterTeam(project.id, team)).toEqual(DONE);
    const first = await d.memberUp(team, "impl-1");
    const second = await d.memberUp(team, "impl-2");
    return { project, team, lead, first, second };
  }

  it("minimizes an agent through the stage's door: the deck written once the frame of the grid without it is in, the tray under it, and no hint", async () => {
    const d = (deck = await startDeck(host()));
    const { project, lead, first, second } = await teamUp(d);
    /** The frame the stage held as the deck first showed `first`
     * minimized — undefined until it did. */
    let held: StageFrame | null | undefined;
    // The store tells its listeners synchronously, as it tells the stage:
    // what is read here is what the stage reads as it renders the write.
    const stop = d.runtime.deckStore.subscribe(() => {
      if (held !== undefined || !(viewOf(d, project)?.minimized ?? []).includes(first)) return;
      held = frameOf(d, project);
    });
    try {
      expect(await d.runtime.stageActions.minimize(project.id, first)).toEqual(DONE);
    } finally {
      stop();
    }
    expect(viewOf(d, project)?.minimized).toEqual([first]);
    expect(held?.ask.view).toEqual({ hidden: [first], maximized: null });
    expect(panesOf(held ?? null)).toEqual([lead, second]);
    expect(held?.frame.tray).toBe(true);
    expect(d.runtime.hints.current()).toBeNull();
  });

  it("refuses to minimize the last agent on its grid: nothing written — the deck's revision and view as they were — and the refusal said in the hint channel", async () => {
    const d = (deck = await startDeck(host()));
    const { project, lead, first, second } = await teamUp(d);
    const stage = d.runtime.stageActions;
    expect(await stage.minimize(project.id, first)).toEqual(DONE);
    expect(await stage.minimize(project.id, second)).toEqual(DONE);
    expect(d.runtime.hints.current()).toBeNull();
    // The deck's own journal first: its flush answered later is a revision
    // of its own, not the minimize's.
    await flushed(d);
    const revision = d.runtime.deckStore.revision();
    const view = viewOf(d, project);

    expect(await stage.minimize(project.id, lead)).toEqual({ kind: "refused", refusal: { kind: "lastVisible" } });
    expect(d.runtime.deckStore.revision()).toBe(revision);
    expect(viewOf(d, project)).toBe(view);
    expect(view?.minimized).toEqual([first, second]);
    expect(panesOf(frameOf(d, project))).toEqual([lead]);
    expect(d.runtime.hints.current()).toEqual({ kind: "minimizeRefused", refusal: { kind: "lastVisible" } });
  });

  it("keeps the chords on the member on loan a maximize shows when the tray takes another, though one more stands behind it: the frame of its maximize, and the target it", async () => {
    const d = (deck = await startDeck(host()));
    d.updateSettings({ suspendedAgentPlacement: "tray" });
    const { project, lead, second } = await teamUp(d);
    const stage = d.runtime.stageActions;
    expect(await stage.minimize(project.id, second)).toEqual(DONE);
    expect(await stage.flipMaximized(project.id, lead)).toEqual(DONE);
    expect(await stage.show(project.id, second)).toEqual(DONE);
    expect(viewOf(d, project)).toMatchObject({ focus: [second], minimized: [second], select: second });

    expect(await d.runtime.orchestrator.suspend(project.id, lead)).toMatchObject({ kind: "suspending" });
    await host().until(
      "the lead is asleep in the tray",
      () => d.phase(lead) === "suspended" && d.settled() && (viewOf(d, project)?.suspendedTray ?? []).includes(lead),
      15_000,
    );

    expect(viewOf(d, project)).toMatchObject({ focus: [second], minimized: [second], suspendedTray: [lead] });
    expect(frameOf(d, project)?.ask.view).toEqual({ hidden: [lead], maximized: second });
    const state = d.runtime.deckStore.getSnapshot();
    expect(paneHotkeyTarget(state.projects, project.id, state.viewByProject, [])?.paneId).toBe(second);
  });
});
