// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Pane } from "../domain/deck";
import { useStatsSessions } from "./useStatsSessions";
import type { StatsSessions } from "./useStatsView";

const live: Pane = { id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" }, session: { id: "s-1", boundAt: "t" } };
const WORKSPACES = [{ id: "ws-1", panes: [] as Pane[] }, { id: "ws-2", panes: [live] }];
const NONE_BLOCKED: Record<string, string> = {};

let root: Root;
beforeEach(() => {
  root = createRoot(document.createElement("div"));
});
afterEach(() => act(() => root.unmount()));

function door() {
  const calls: string[] = [];
  let latest: StatsSessions | null = null;
  const Host = ({ workspaces, blocked }: { workspaces: typeof WORKSPACES; blocked: Record<string, string> }) => {
    // Fresh closures each render, as the app's controller hands them.
    latest = useStatsSessions({
      workspaces,
      blocked,
      closeStats: () => void calls.push("close"),
      showPane: (wsId, paneId) => void calls.push(`show ${wsId}/${paneId}`),
    });
    return null;
  };
  const render = (workspaces = WORKSPACES, blocked = NONE_BLOCKED) => {
    act(() => root.render(createElement(Host, { workspaces, blocked })));
    return present(latest, "the door");
  };
  return { sessions: render(), calls, render };
}

describe("Statistics' door to a session's pane", () => {
  it("knows a session a pane holds, by agent and id", () => {
    const { sessions } = door();
    expect(sessions.held({ agent: "claude", sessionId: "s-1" })).toBe(true);
    expect(sessions.held({ agent: "codex", sessionId: "s-1" })).toBe(false);
  });

  it("closes the dialog first, then brings the pane in front in its workspace", () => {
    const { sessions, calls } = door();
    sessions.reveal({ agent: "claude", sessionId: "s-1" });
    expect(calls).toEqual(["close", "show ws-2/p1"]);
  });

  it("opens nothing for a session no pane holds any longer", () => {
    const { sessions, calls } = door();
    sessions.reveal({ agent: "claude", sessionId: "gone" });
    expect(calls).toEqual([]);
  });

  it("answers by one function across renders, and by a new one once the panes or their blocks change", () => {
    const { sessions, render } = door();
    const { held } = sessions;
    expect(render().held).toBe(held);
    // The pane closed.
    const closed = render([{ id: "ws-2", panes: [] }]);
    expect(closed.held).not.toBe(held);
    expect(closed.held({ agent: "claude", sessionId: "s-1" })).toBe(false);
    expect(render(WORKSPACES, { p1: "/gone" }).held).not.toBe(held);
  });

  it("brings a pane in front by one function for good, wherever the pane is by then", () => {
    const { sessions, calls, render } = door();
    expect(render([{ id: "ws-3", panes: [live] }]).reveal).toBe(sessions.reveal);
    sessions.reveal({ agent: "claude", sessionId: "s-1" });
    expect(calls).toEqual(["close", "show ws-3/p1"]);
  });
});
