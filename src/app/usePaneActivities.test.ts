// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { AgentStatusEvent } from "@keepdeck/plugin-api";
import type { PaneActivity } from "../domain/status";
import {
  createAgentStatusTracker,
  type AgentStatusTracker,
} from "./agentStatusTracker";
import { usePaneActivities } from "./usePaneActivities";
import { statusEdge } from "../testing/values.test-support";

/**
 * The seam between the live tracker and whatever draws from it.
 *
 * The maths on either side is pinned pure — the ladder in `domain/status`,
 * the marks in `presentation/stripView` — so what is left to hold here is the
 * one thing neither can: that an edge landing reaches a render at all, and
 * that the snapshot keeps its identity when nothing lands, which is what
 * lets one subscription serve a whole list of workspaces holding lists of
 * teams without folding them again on every unrelated render.
 */
describe("usePaneActivities", () => {
  let host: HTMLElement;
  let root: Root;
  let statusTracker: AgentStatusTracker;
  let latest: ReadonlyMap<string, PaneActivity>;
  let renders = 0;

  function Probe() {
    latest = usePaneActivities(statusTracker);
    renders += 1;
    return null;
  }

  const render = () => act(() => root.render(createElement(Probe)));

  const reportEdge = (paneId: string, edge: AgentStatusEvent) =>
    act(() => statusTracker.report(paneId, { agent: "claude", edge }));

  beforeEach(() => {
    renders = 0;
    statusTracker = createAgentStatusTracker();
    statusTracker.registerNormalizer(
      "claude",
      (payload) => statusEdge(payload),
    );
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    render();
  });

  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  it("re-renders with the pane an edge just spoke about", () => {
    expect(latest.get("pane-1")).toBeUndefined();
    reportEdge("pane-1", { kind: "turn-start", at: 1 });
    expect(latest.get("pane-1")?.state).toBe("working");
    const working = latest;
    reportEdge("pane-1", { kind: "turn-end", at: 2 });
    expect(latest.get("pane-1")?.state).toBe("done");
    act(() => statusTracker.clear("pane-1"));
    expect(latest.has("pane-1")).toBe(false);
    expect(working.get("pane-1")?.state).toBe("working");
  });

  it("keeps the activity snapshot across mode changes and unrelated renders", () => {
    reportEdge("pane-1", { kind: "turn-start", at: 1 });
    const before = latest;
    const rendersBefore = renders;
    reportEdge("pane-1", { kind: "permission-mode", mode: "auto", at: 2 });
    expect(renders).toBe(rendersBefore);
    render();
    expect(renders).toBeGreaterThan(rendersBefore);
    expect(latest).toBe(before);
  });
});
