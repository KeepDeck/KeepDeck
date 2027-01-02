// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { ProjectRef } from "../../domain/projectInstance";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { STUB_PLUGIN_ID } from "../../testing/host/stubPlugin";

/**
 * Bringing an agent in front of the person by `agent.focus`, end to end on
 * the app itself: called for the person through a plugin — as the voice
 * calls it — it shows the agent as a tray chip does; called by an agent, it
 * reveals it. What is waited for is the deck's own word: the view written,
 * the agent selected.
 */
describe("agent.focus, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const viewOf = (d: Deck, project: ProjectRef) => d.runtime.deckStore.getSnapshot().viewByProject[project.id];

  /** A team of three up and bound — its lead, an impl and a reviewer — open
   * on the stage, the impl minimized and the lead maximized over the
   * reviewer. */
  async function minimizedUnderMaximize(d: Deck) {
    const project = await d.projectUp();
    const lead = await d.addAgent({ role: "lead" });
    const team = d.pane(lead).team.teamId;
    const impl = await d.addAgent({ role: "impl-1", team });
    const reviewer = await d.addAgent({ role: "reviewer-1", team });
    for (const paneId of [lead, impl, reviewer]) await d.upAndBound(paneId);
    expect(await d.runtime.stageActions.enterTeam(project.id, team)).toEqual({ kind: "done" });
    expect(await d.runtime.stageActions.minimize(project.id, impl)).toEqual({ kind: "done" });
    expect(await d.runtime.stageActions.flipMaximized(project.id, lead)).toEqual({ kind: "done" });
    return { project, lead, impl };
  }

  it("shows the agent the person addresses through a plugin as a tray chip does: in the maximize up on its grid", async () => {
    const d = (deck = await startDeck(host()));
    const { project, impl } = await minimizedUnderMaximize(d);
    const commands = d.stub.commands;
    if (commands === null) throw new Error("the stub plugin is not active");

    expect(await commands.execute("agent.focus", { agent: impl, project: project.id })).toMatchObject({ ok: true });
    const journal = d.journal();
    expect(journal[journal.length - 1]).toMatchObject({ commandId: "agent.focus", source: { kind: "plugin", pluginId: STUB_PLUGIN_ID } });
    await host().until("the impl is selected", () => viewOf(d, project)?.select === impl);
    expect(viewOf(d, project)?.focus).toEqual([impl]);
    // On loan to the maximize: it keeps the reason it was hidden by.
    expect(viewOf(d, project)?.minimized).toEqual([impl]);
  });

  it("reveals the agent an agent addresses: the maximize taken off, the agent in its place", async () => {
    const d = (deck = await startDeck(host()));
    const { project, lead, impl } = await minimizedUnderMaximize(d);

    expect(await d.ask(lead, "agent.focus", { agent: impl })).toMatchObject({ ok: true });
    await host().until("the impl is selected", () => viewOf(d, project)?.select === impl);
    expect(viewOf(d, project)?.focus).toBeUndefined();
    expect(viewOf(d, project)?.minimized ?? []).toEqual([]);
  });
});
