// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppRuntimeProvider } from "../runtimeContext";
import type { TerminalSurface } from "../terminalSurface";
import { createFileOpenManager, TerminalSurfaceProvider } from "../testing";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { pluginTerminalView } from "./pluginTerminalView";

/** The terminal view a plugin is handed shows its own terminals and nothing
 * else: whose terminal is which session is `terminalOf`'s to answer. */
describe("pluginTerminalView", () => {
  let host: HTMLElement;
  let root: Root;
  const shown: SessionId[] = [];
  const surface: TerminalSurface = {
    hole(_element, session) {
      shown.push(session);
      return { search: () => {}, input: () => {}, form: () => {}, release: () => {} };
    },
  };
  const fileOpen = createFileOpenManager(() => [], async () => {}, () => {});

  beforeEach(() => {
    shown.length = 0;
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  it("shows the plugin's own terminal through a hole of its session's, and nothing for one that is not its", () => {
    const terminalOf = vi.fn((pluginId: string, terminal: string) => (pluginId === "p.run" && terminal === "12" ? 12 : null));
    const View = pluginTerminalView("p.run", terminalOf);
    const render = (terminal: string) =>
      act(() =>
        root.render(
          createElement(
            AppRuntimeProvider,
            { runtime: { fileOpen, openReference: () => null, shell: { openUrl: async () => {}, listApplications: async () => [] } } },
            createElement(TerminalSurfaceProvider, { surface }, createElement(View, { terminal, input: false, cwd: "/wt" })),
          ),
        ),
      );
    render("12");
    expect(shown).toEqual([12]);
    expect(host.querySelector(".terminal-view")).not.toBeNull();
    render("13");
    expect(terminalOf).toHaveBeenLastCalledWith("p.run", "13");
    expect(host.querySelector(".terminal-view")).toBeNull();
    expect(shown).toEqual([12]);
  });
});
