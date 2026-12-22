// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Seat } from "../../ipc/generated/roles/Seat";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createAgentStatusTracker } from "../../app/testing";
import type { AgentReach } from "../../domain/deck";
import { TellButton } from "./TellButton";

/** Whoever the catalog says runs the board; undefined before it answers. */
const catalog = vi.hoisted(() => ({ runner: undefined as Seat | null | undefined }));
vi.mock("../../app/useRosterAnswers", () => ({ useBoardRunner: () => catalog.runner }));
/** How the machine says their agent stands. */
const machine = vi.hoisted(() => ({ reach: null as AgentReach | null }));
vi.mock("../../app/useAgentReach", () => ({ useAgentReach: () => machine.reach }));

describe("TellButton", () => {
  let host: HTMLElement;
  let root: Root;
  const onTell = vi.fn();
  const button = () => host.querySelector("button");

  const render = () => {
    const props = { seats: [], agentAt: (role: string) => ({ role, pane: { kind: "pane" as const, paneId: "pane-1", stopped: false } }), held: false, telling: false, onTell };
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
    machine.reach = { kind: "down", why: "exited" };
    render();
    expect(button()?.disabled).toBe(true);
  });
});
