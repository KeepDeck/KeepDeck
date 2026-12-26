import { expect, it } from "vitest";
import type { VisibleView } from "@keepdeck/plugin-api";
import { createRunModel } from "./runView";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", cwd: "/repo", name: "app", panes: [], teams: [] },
};

it("ignores an old launch after a newer action, a hidden visit or disposal", () => {
  const view = createRunModel(panel);
  const old = view.afterLaunch();
  view.pick("chosen");
  old("late");
  expect(view.getSnapshot()?.picked).toBe("chosen");
  const pending = view.afterLaunch();
  view.update({ place: "hidden" });
  expect(view.getSnapshot()).toBeNull();
  view.update(panel);
  pending("from last visit");
  expect(view.getSnapshot()?.picked).toBe("chosen");
  const closed = view.afterLaunch();
  view.hideLog();
  closed("hidden");
  expect(view.getSnapshot()?.logOpen).toBe(false);
  const latest = view.afterLaunch();
  latest("latest");
  expect(view.getSnapshot()).toMatchObject({ picked: "latest", logOpen: true });
  const last = view.afterLaunch();
  view.dispose();
  last("retired");
  view.update(panel);
  expect(view.getSnapshot()).toBeNull();
});
