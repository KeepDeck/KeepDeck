// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { createDeckStore, type DeckStore } from "../../app/testing";
import { useDeck } from "../../app/useDeck";
import { useGoTo } from "../../app/useGoTo";
import { useModalRouter } from "../../app/useModalRouter";
import { findWorkspace, openTeamOf } from "../../domain/deck";
import { deckState, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import { GoToWindow } from "./GoToWindow";

const NONE = new Map();

/** The palette over a deck of two workspaces, held by the owner the app
 * mounts; the doors write the deck as the stage's writer does. */
describe("GoToWindow", () => {
  let root: Root;
  let store: DeckStore;
  let restore = () => {};
  const showPane = vi.fn();
  const activateTeam = (wsId: string, teamId: string) => void store.dispatchAll([{ type: "selectWorkspace", id: wsId }, { type: "openTeam", wsId, teamId }]);
  function Probe({ blocked }: { blocked: boolean }) {
    const deck = useDeck(store);
    const modal = useModalRouter({ transactionOpen: false });
    const active = findWorkspace(deck.workspaces, deck.activeId);
    const openTeamId = (active && openTeamOf(active, deck.viewOf(deck.activeId))?.id) ?? null;
    const goTo = useGoTo({ deck, openTeamId, activities: NONE, runView: { blocked: {}, wakeFailed: {} }, modal, blocked: blocked || modal.anyDialogOpen, doors: { activateTeam, showPane } });
    return goTo.window && createElement(GoToWindow, goTo.window);
  }
  const draw = (blocked = false) => act(() => root.render(createElement(Probe, { blocked })));
  const field = () => document.querySelector<HTMLInputElement>(".palette__field");
  const key = (name: string, more: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...more });
    act(() => void (field() ?? document.body).dispatchEvent(event));
    return event;
  };
  // The Cyrillic letter of the same key.
  const cmdK = () => key("л", { code: "KeyK", metaKey: true });
  const onScreen = () => store.getSnapshot().activeId;
  const active = () => document.querySelector(".palette__item--active .palette__name")?.textContent;

  beforeEach(() => {
    installResizeObserver();
    restore = pinListViewport("palette__list", 400, 640, 34);
    showPane.mockClear();
    store = createDeckStore(deckState({
      workspaces: [teamedWorkspace("one", ["a-lead"], "api"), teamedWorkspace("two", ["d-lead", "d-impl"], "docs"), teamedWorkspace("three", ["w-lead"], "web")],
      activeId: "one",
      viewByWs: { one: { teamOpen: "api" } },
    }));
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    draw();
  });
  afterEach(() => {
    act(() => root.unmount());
    restore();
  });

  it("goes back to the team before by ⌘K and Enter, there and back, in whatever workspace it is", () => {
    act(() => activateTeam("three", "web"));
    cmdK();
    key("Enter");
    expect([onScreen(), field()]).toEqual(["one", null]);
    cmdK();
    key("Enter");
    expect(onScreen()).toBe("three");
  });

  it("looks inside a team by Tab and comes back to it by Tab, and there takes an agent to its pane", () => {
    cmdK();
    key("ArrowDown");
    const left = active();
    key("Tab");
    expect(document.querySelector(".palette__crumb")?.textContent).toBe(left);
    key("Tab");
    expect([document.querySelector(".palette__crumb"), active(), onScreen()]).toEqual([null, left, "one"]);
    key("Tab");
    key("Enter");
    expect(showPane.mock.calls).toEqual([["three", "w-lead"]]);
  });

  it("does nothing under a modal window, and leaves the keys to it", () => {
    draw(true);
    expect([cmdK().defaultPrevented, field()]).toEqual([false, null]);
    draw(false);
    expect([cmdK().defaultPrevented, field() !== null]).toEqual([true, true]);
  });
});
