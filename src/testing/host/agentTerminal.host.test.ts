// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { startDeck, type Deck } from "./deck";
import { useHost } from "./host";
import { claimTerminals } from "./terminals";

/**
 * An agent's pane on the app itself: its program runs in a Pane session,
 * a terminal in the window's core, and the pane shows it through a hole —
 * the launch overlay over it until the terminal says its program spoke, the
 * pane named by the title the program gives its terminal. A later page
 * life's claim is a reload: it stops the program, as a reload always has.
 */
describe("an agent's terminal, on the app itself", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let root: Root | null = null;

  afterEach(() => {
    if (root) act(() => root?.unmount());
    root = null;
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  it("is launched only once its page life's claim is in: a Pane opened before it would have no screen", async () => {
    const claim = host().hold({ reply: "term_claim" });
    const d = (deck = await startDeck(host()));
    await claim.caught;
    const paneId = await d.addAgent({ role: "lead" });
    await new Promise((resolve) => setTimeout(resolve, 500));
    expect(d.launches(paneId)).toEqual([]);
    claim.release();
    await d.upAndBound(paneId);
    expect(d.launches(paneId)).toHaveLength(1);
  });

  it("is launched as a Pane: its first output drops the overlay, its title names the pane, a later claim stops it", async () => {
    const d = (deck = await startDeck(host()));
    // The terminal's word that its program spoke is held on its way.
    const spoke = host().hold({ heard: '"kind":"launched"' });
    const { ws, paneId } = await d.agentUp();
    expect(d.launches(paneId)).toHaveLength(1);
    const session = d.session(paneId);
    if (session === null) throw new Error("the agent has no session");
    // A Pane session's bytes go to its terminal, which the display shows.
    await until("its terminal shows what it printed", () => d.output(paneId).includes("stub: ready"));

    // The pane as the deck mounts it — the modules the deck's page runs on.
    const { AgentTerminal } = await import("../../components/agent/AgentTerminal");
    const { AppRuntimeProvider } = await import("../../app/runtimeContext");
    const { TerminalSurfaceProvider } = await import("../../app/terminalSurfaceContext");
    const { createDeckActions } = await import("../../app/deckActions");
    const { setPaneAutoTitle } = createDeckActions(d.runtime.deckStore);
    const pane = createElement(AgentTerminal, {
      paneId,
      session,
      visible: true,
      selected: false,
      keyboardFocusEnabled: true,
      onExit: () => {},
      onSpawnError: () => {},
      onTitle: (title: string) => setPaneAutoTitle(ws.id, paneId, title),
    });
    const surface = { hole: () => () => {} };
    root = createRoot(document.body.appendChild(document.createElement("div")));
    act(() => root?.render(createElement(AppRuntimeProvider, { runtime: d.runtime }, createElement(TerminalSurfaceProvider, { surface }, pane))));
    const overlay = () => document.querySelector(".terminal-pane__launching");
    expect(document.querySelector(".terminal-hole")).not.toBeNull();
    expect(overlay()).not.toBeNull();

    spoke.release();
    await until("the overlay dropped", () => overlay() === null);

    await d.type(paneId, "title Fixing the header");
    await until("the pane is named by its terminal's title", () => d.pane(paneId).autoTitle === "Fixing the header");

    // A page life after this one: the reload stops the program.
    await claimTerminals();
    await until("its program was stopped", () => !(d.slot(paneId) === "live" && d.session(paneId) === session));
  });
});
