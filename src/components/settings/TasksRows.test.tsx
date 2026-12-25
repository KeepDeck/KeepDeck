// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "../../domain/settings";
import { DEFAULT_SETTINGS } from "../../domain/settings";
import { tasksEnableStatus } from "../../app/testing";
import type { BoardFeed } from "../../app/tasks/boardFeed";
import { offWaitingHint } from "../../presentation/tasks";
import { TasksRows } from "./TasksRows";
import { present } from "@keepdeck/plugin-api/testing";

// The boards as the runtime hands them out, off until a test switches them.
const boards = vi.hoisted(() => ({ feed: null as BoardFeed | null }));
vi.mock("../../app/runtimeContext", async () => {
  const access = (await import("../../app/testing")).boardsOff();
  boards.feed = access.feed;
  return (await import("../../app/runtimeContext.test-support")).runtimePartsModule({ tasks: access });
});
const feed = () => present(boards.feed, "the boards' feed");

const settings = vi.hoisted(() => ({ current: null as Settings | null }));
const settingsWrite = vi.hoisted(() => ({ updateSettings: vi.fn() }));
vi.mock("../../app/useSettings", async () =>
  (await import("../../app/testing")).settingsHooksOver(settings, settingsWrite.updateSettings),
);
const mcpStatus = vi.hoisted(() => ({ socket: null as string | null }));
vi.mock("../../app/mcp/useMcpStatus", () => ({
  useMcpStatus: () => ({
    socket: mcpStatus.socket,
    error: null,
    refused: [],
  }),
}));

describe("TasksRows", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    settingsWrite.updateSettings.mockReset();
    settings.current = { ...DEFAULT_SETTINGS };
    mcpStatus.socket = null;
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const mount = () => act(() => root.render(createElement(TasksRows)));
  const buttons = () =>
    new Map(
      Array.from(host.querySelectorAll<HTMLButtonElement>("button")).map((b) => [
        b.textContent ?? "",
        b,
      ]),
    );

  it("writes the tasks key and marks the stored value active", () => {
    mount();
    expect(present(buttons().get("On"), "entry \"On\" in buttons()").className).toContain("form__type--active");
    act(() => present(buttons().get("Off"), "entry \"Off\" in buttons()").click());
    expect(settingsWrite.updateSettings).toHaveBeenCalledWith({ tasks: false });
    settings.current = { ...DEFAULT_SETTINGS, tasks: false };
    mount();
    expect(present(buttons().get("Off"), "entry \"Off\" in buttons()").className).toContain("form__type--active");
  });

  it("promises no delivery: the hint says agents learn of a task from mail", () => {
    mount();
    expect(host.textContent).toContain("from a teammate’s mail, never from the board");
    expect(host.textContent).not.toContain("experimental");
  });

  it("says Off is waiting while the setting reads Off and the boards are still on, and nothing once they let go", () => {
    settings.current = { ...DEFAULT_SETTINGS, tasks: false };
    act(() => feed().switched(true));
    mount();
    expect(host.textContent).toContain(present(offWaitingHint(false, true), "the waiting hint"));
    act(() => feed().switched(false));
    expect(host.textContent).not.toContain("Off is waiting");
    // On, with the boards on: nothing waits.
    settings.current = { ...DEFAULT_SETTINGS, tasks: true };
    act(() => feed().switched(true));
    mount();
    expect(host.textContent).not.toContain("Off is waiting");
    act(() => feed().switched(false));
  });

  it("says why a turn-on was refused, and nothing once it is Off", () => {
    settings.current = { ...DEFAULT_SETTINGS, tasks: true };
    mount();
    act(() => tasksEnableStatus.record({ ok: false, desired: true, detail: "no home folder" }));
    expect(host.querySelector('[role="alert"]')?.textContent).toContain("no home folder");
    act(() => tasksEnableStatus.record({ ok: true, desired: false, detail: null }));
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it("says the socket is down only while it is, and only while tasks are on", () => {
    settings.current = { ...DEFAULT_SETTINGS, tasks: true };
    mount();
    expect(host.textContent).toContain("MCP socket is down");
    mcpStatus.socket = "/home/mcp.sock";
    mount();
    expect(host.textContent).not.toContain("MCP socket is down");
    mcpStatus.socket = null;
    settings.current = { ...DEFAULT_SETTINGS, tasks: false };
    mount();
    expect(host.textContent).not.toContain("MCP socket is down");
  });
});
