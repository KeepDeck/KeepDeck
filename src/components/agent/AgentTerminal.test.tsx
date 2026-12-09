// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PaneSink } from "../../app/usePaneTerminal";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { createFileOpenManager, TerminalSurfaceProvider } from "../../app/testing";
import { createPaneInputFocusController } from "../../presentation/paneInputFocusController";

// The pane's session as the registry tells it: the view the terminal
// attaches, which the case speaks to, and whether the program spoke yet.
const registry = vi.hoisted(() => ({
  launched: false,
  sinks: [] as PaneSink[],
}));
vi.mock("../../app/usePaneTerminal", () => {
  const port = {
    isLaunched: () => registry.launched,
    attach: (_paneId: string, sink: PaneSink) => {
      registry.sinks.push(sink);
      return () => registry.sinks.splice(registry.sinks.indexOf(sink), 1);
    },
  };
  return { usePaneTerminal: () => port };
});
// The title the terminal was last given, as the case sets it.
const titles = vi.hoisted(() => ({ current: null as string | null, listeners: new Set<() => void>() }));
vi.mock("../../app/useTerminalTitle", async () => {
  const { useSyncExternalStore } = await import("react");
  const subscribe = (listener: () => void) => {
    titles.listeners.add(listener);
    return () => titles.listeners.delete(listener);
  };
  return { useTerminalTitle: () => useSyncExternalStore(subscribe, () => titles.current) };
});

import { AgentTerminal, type AgentTerminalProps } from "./AgentTerminal";

const holes: number[] = [];
const surface = {
  hole: (_element: HTMLElement, session: number) => {
    holes.push(session);
    return () => {};
  },
};
const paneInputFocus = createPaneInputFocusController();
// Its hole's link openers, which no case clicks.
const fileOpen = createFileOpenManager(() => [], () => Promise.resolve(), () => {});
const shell = { openUrl: async () => {}, listApplications: async () => [] };

let root: Root;
beforeEach(() => {
  registry.launched = false;
  registry.sinks.splice(0);
  titles.current = null;
  holes.splice(0);
  document.body.innerHTML = "";
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(() => act(() => root.unmount()));

const props = (over: Partial<AgentTerminalProps> = {}): AgentTerminalProps => ({
  paneId: "pane-1",
  session: 4,
  visible: true,
  selected: false,
  keyboardFocusEnabled: true,
  onExit: () => {},
  onSpawnError: () => {},
  onTitle: () => {},
  ...over,
});

function mount(over: Partial<AgentTerminalProps> = {}): void {
  act(() =>
    root.render(
      createElement(AppRuntimeProvider, { runtime: { paneInputFocus, fileOpen, shell } }, createElement(TerminalSurfaceProvider, { surface }, createElement(AgentTerminal, props(over)))),
    ),
  );
}

const overlay = () => document.querySelector(".terminal-pane__launching");
const hole = () => document.querySelector(".terminal-hole");
const tell = (hear: (sink: PaneSink) => void) => act(() => registry.sinks.forEach(hear));

describe("AgentTerminal — an agent's terminal in its pane", () => {
  it("shows its session's terminal through a hole, once there is a session", () => {
    mount({ session: null });
    expect(hole()).toBeNull();
    mount({ session: 4 });
    expect(hole()).not.toBeNull();
    expect(holes).toEqual([4]);
  });

  it("covers the terminal with the launch overlay until its program speaks", () => {
    mount();
    expect(overlay()).not.toBeNull();
    tell((sink) => sink.onLaunched());
    expect(overlay()).toBeNull();
  });

  it("opens straight to a terminal whose program already spoke", () => {
    registry.launched = true;
    mount();
    expect(overlay()).toBeNull();
  });

  it("arms the overlay again for a new session, which has not spoken", () => {
    mount();
    tell((sink) => sink.onLaunched());
    mount({ session: 5 });
    expect(overlay()).not.toBeNull();
  });

  it("drops the overlay for a program that ended, or never started, and says so", () => {
    const onExit = vi.fn();
    const onSpawnError = vi.fn();
    mount({ onExit, onSpawnError });
    tell((sink) => sink.onExit(3, false));
    expect(overlay()).toBeNull();
    expect(onExit).toHaveBeenCalledExactlyOnceWith(3, false);
    tell((sink) => sink.onSpawnError("ENOENT", true));
    expect(onSpawnError).toHaveBeenCalledExactlyOnceWith("ENOENT", true);
  });

  it("names the pane by its terminal's title", () => {
    const onTitle = vi.fn();
    mount({ onTitle });
    expect(onTitle).not.toHaveBeenCalled();
    act(() => {
      titles.current = "claude: fix the header";
      titles.listeners.forEach((listener) => listener());
    });
    expect(onTitle).toHaveBeenCalledExactlyOnceWith("claude: fix the header");
  });

  it("gives the hole's input the keyboard while the pane is the selected one, and takes it back", () => {
    mount({ selected: true });
    const input = document.querySelector("textarea");
    expect(document.activeElement).toBe(input);
    mount({ selected: true, keyboardFocusEnabled: false });
    expect(document.activeElement).not.toBe(input);
  });
});
