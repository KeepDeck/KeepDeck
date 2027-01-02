// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import { createProjectInstance } from "../domain/projectInstance";
import type { DeckState, Project } from "../domain/deck";
import { deckState } from "../domain/deck/reducer.testSupport";
import {
  closedProjects,
  createPluginDeckBridge,
  type PluginDeckSide,
} from "./pluginDeckBridge";
import { createDeckStore } from "./deckStore";
import { createDeckActions } from "./deckActions";

const ref = (id: string, instance = createProjectInstance()) => ({
  id,
  instance,
});

describe("closedProjects", () => {
  it("names exactly the ids that disappeared", () => {
    const a = ref("a");
    const b = ref("b");
    const c = ref("c");
    expect(closedProjects([a, b, c], [a, c])).toEqual([b]);
  });

  it("is empty on growth, reorder, and the first render", () => {
    const a = ref("a");
    const b = ref("b");
    expect(closedProjects([], [a])).toEqual([]);
    expect(closedProjects([a, b], [b, a, ref("c")])).toEqual([]);
  });

  it("reports several removals at once (multi-close on hydrate)", () => {
    const previous = [ref("a"), ref("b"), ref("c")];
    expect(closedProjects(previous, [])).toEqual(previous);
  });

  it("reports the old lifetime when the same public id is reused", () => {
    const old = ref("ws-3");
    expect(closedProjects([old], [ref("ws-3")])).toEqual([old]);
  });
});

/**
 * `onPaneSelected` is the only signal a RESIDENT plugin surface has for "the
 * user moved to another project" — it takes no props and the contract has no
 * deck reader. The git plugin's diff peek drops itself on it, and every test
 * over there fires the event through a fake context, so nothing but this
 * guards the emission itself: narrowing this effect's dependencies would leave
 * a full-window diff of the project the user left sitting over the one they
 * went to, with the whole suite green.
 */
describe("plugin deck bridge pane-selected emission", () => {
  const project = (id: string): Project => ({
    id,
    instance: createProjectInstance(),
    name: id,
    folders: [{ id: "root", path: `/${id}` }],
    worktreeBaseDir: null,
    panes: [],
    plugins: {},
  });

  function harness() {
    const emitted: Array<{ project: { id: string }; paneId: string | null }> =
      [];
    const plugins: PluginDeckSide = {
      pluginDeckEvents: {
        emitProjectClosed: vi.fn(),
        emitDeckChanged: vi.fn(),
        emitPaneSelected: (e) => {
          emitted.push(e);
        },
      },
      wireDeckAccess: vi.fn(),
    };
    const store = createDeckStore();
    const actions = createDeckActions(store);
    const bridge = createPluginDeckBridge(store, plugins);
    const render = async (deck: DeckState) => {
      actions.hydrate(deck);
      await Promise.resolve();
    };
    return { emitted, render, unmount: () => bridge.dispose() };
  }

  /** A deck with nothing selected in any project. */
  const deckOf = (projects: Project[], activeId: string) =>
    deckState({ projects, activeId });

  it("fires when the ACTIVE PROJECT changes, naming the new one", async () => {
    const a = project("ws-a");
    const b = project("ws-b");
    const rig = harness();

    await rig.render(deckOf([a, b], a.id));
    expect(rig.emitted.map((e) => e.project.id)).toEqual(["ws-a"]);

    // Nothing about the selection changed — only which project is active.
    await rig.render(deckOf([a, b], b.id));

    expect(rig.emitted.map((e) => e.project.id)).toEqual(["ws-a", "ws-b"]);
    await rig.unmount();
  });

  it("does not re-fire when neither the active project nor the selection moved", async () => {
    const a = project("ws-a");
    const rig = harness();

    await rig.render(deckOf([a], a.id));
    await rig.render(deckOf([a], a.id));

    expect(rig.emitted).toHaveLength(1);
    await rig.unmount();
  });
});
