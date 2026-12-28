// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Seat } from "../../ipc/generated/roles/Seat";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createAgentStatusTracker } from "../../app/testing";
import type { AgentLifecycle } from "../../domain/deck";
import { HandOverWords, TellButton } from "./TellButton";

/** Whoever the catalog says runs the board; undefined before it answers. */
const catalog = vi.hoisted(() => ({ runner: undefined as Seat | null | undefined }));
vi.mock("../../app/useRosterAnswers", () => ({ useBoardRunner: () => catalog.runner }));
/** How the machine says their agent stands. */
const machine = vi.hoisted(() => ({ reach: null as AgentLifecycle | null }));
vi.mock("../../app/useAgentLifecycle", () => ({ useAgentLifecycle: () => machine.reach }));

describe("HandOverWords", () => {
  it("wait for who runs the board when the task was made for somebody, who may be them", () => {
    const host = document.createElement("div");
    const root = createRoot(host);
    const said = (assignee: string | null) => {
      act(() => root.render(createElement(HandOverWords, { taskId: "task-4", assignee, waits: false, seats: [] })));
      return host.textContent;
    };
    catalog.runner = undefined;
    expect(said("lead")).toBe("");
    expect(said(null)).toBe("The board tells no one: ask the lead to hand task-4 over");
    catalog.runner = { address: "lead", roleId: "chief" };
    expect(said("lead")).toBe("The board tells no one: ask the lead to start on task-4");
    expect(said("impl-1")).toBe("The board tells no one: ask the lead to start impl-1 on task-4");
    catalog.runner = null;
    expect(said("lead")).toBe("The board tells no one: ask the lead to start lead on task-4");
    act(() => root.unmount());
  });
});

describe("TellButton", () => {
  let host: HTMLElement;
  let root: Root;
  const onTell = vi.fn();
  const button = () => host.querySelector("button");

  const render = () => {
    const props = { seats: [], agentAt: (role: string) => ({ role, pane: { kind: "pane" as const, paneId: "pane-1" } }), held: false, telling: false, onTell };
    act(() => root.render(createElement(AppRuntimeProvider, { runtime: { statusTracker: createAgentStatusTracker() } }, createElement(TellButton, props))));
  };

  beforeEach(() => {
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    machine.reach = { kind: "running" };
    onTell.mockClear();
  });
  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  it("is not there until the catalog says who runs the board, and off with nobody", () => {
    catalog.runner = undefined;
    render();
    expect(button()).toBeNull();
    catalog.runner = null;
    render();
    expect([button()?.textContent, button()?.disabled]).toEqual(["Tell the lead", true]);
  });

  it("tells whoever it is, at their pane — while their agent is up, as the machine says it", () => {
    catalog.runner = { address: "lead", roleId: "chief" };
    render();
    act(() => button()?.click());
    expect(onTell).toHaveBeenCalledExactlyOnceWith("lead", "pane-1");
    machine.reach = { kind: "exited" };
    render();
    expect(button()?.disabled).toBe(true);
  });
});
