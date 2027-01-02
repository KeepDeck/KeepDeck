// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeckAction } from "../domain/deck";
import { deckState, project } from "../domain/deck/reducer.testSupport";
import { createDragManager, type CancelReason, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { cancelDragOnDeck } from "./deckDragCancel";
import { createDeckStore, type DeckStore } from "./deckStore";

const AT = "2026-01-01T00:00:00Z";

describe("cancelDragOnDeck — the deck ends the app's pointer drag when it moves what the drag stands on", () => {
  let deck: DeckStore;
  let drags: DragManager;
  let stop: () => void;
  let cancels: CancelReason[];
  /** How the gesture's starter ends it quietly; none for a press refused. */
  let end: (() => void) | null;

  beforeEach(() => {
    cancels = [];
    end = () => {};
    // `ws-1` in front with its team open — `p1` and `p2` on the stage —
    // and `ws-2` behind it.
    deck = createDeckStore(
      deckState({
        projects: [project("ws-1", ["p1", "p2"]), project("ws-2", ["q1"])],
        activeId: "ws-1",
        viewByProject: { "ws-1": { teamOpen: "team-ws-1" } },
      }),
    );
    drags = createDragManager();
    stop = cancelDragOnDeck(deck, drags);
  });

  afterEach(() => {
    stop();
    end?.();
    // The press let go: the release a cancelled gesture swallows is spent.
    window.dispatchEvent(pointerEvent("pointerup"));
    document.body.innerHTML = "";
    vi.restoreAllMocks();
  });

  /** A gesture from the press itself — no hold, no threshold — holding
   * `tiles`. */
  const startGesture = (tiles: readonly string[] = []) => {
    end = drags.start(pointerEvent("pointerdown"), {
      source: "drag",
      tiles,
      onCancel: (_frame, reason) => cancels.push(reason),
    });
  };
  const dispatch = (action: DeckAction) => void deck.dispatch(action);
  const order = () => deck.getSnapshot().projects.map((project) => project.id);

  it("ends the drag when another project comes to the front", () => {
    startGesture();
    dispatch({ type: "selectProject", id: "ws-2" });
    expect(cancels).toEqual(["deck"]);
    expect(drags.current()).toBeNull();
  });

  it("keeps the strip's drag through the reorder it writes itself", () => {
    startGesture();
    dispatch({ type: "moveProject", id: "ws-2", place: { before: "ws-1" } });
    expect(order()).toEqual(["ws-2", "ws-1"]);
    expect(cancels).toEqual([]);
    expect(drags.current()).not.toBeNull();
  });

  it("asks the manager nothing while no drag runs", () => {
    const cancel = vi.spyOn(drags, "cancel");
    dispatch({ type: "selectProject", id: "ws-2" });
    dispatch({ type: "closeTeam", projectId: "ws-1" });
    expect(cancel).not.toHaveBeenCalled();
  });

  it("weighs a change against the deck just before it, drag or no drag", () => {
    dispatch({ type: "selectProject", id: "ws-2" });
    startGesture();
    dispatch({ type: "moveProject", id: "ws-2", place: { before: "ws-1" } });
    expect(order()).toEqual(["ws-2", "ws-1"]);
    expect(cancels).toEqual([]);
    expect(drags.current()).not.toBeNull();
  });

  it("stops weighing the deck once stopped", () => {
    stop();
    startGesture();
    dispatch({ type: "selectProject", id: "ws-2" });
    expect(cancels).toEqual([]);
    expect(drags.current()).not.toBeNull();
  });

  it("ends a drag holding a tile when that tile leaves the stage, not another", () => {
    startGesture(["p1"]);
    dispatch({ type: "closeAgent", projectId: "ws-1", paneId: "p2", at: AT });
    expect(cancels).toEqual([]);
    dispatch({ type: "closeAgent", projectId: "ws-1", paneId: "p1", at: AT });
    expect(cancels).toEqual(["deck"]);
  });
});
