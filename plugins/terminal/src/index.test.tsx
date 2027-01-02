// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { PluginSessions, ProjectPlace, ViewInstance, ProjectSnapshot } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { createFakeHost, fakeManifest } from "../../../packages/plugin-guest/src/fakeHost";
import plugin from "./index";

const defaultProject: ProjectSnapshot = {
  id: "ws", instance: "one", name: "Example", cwd: "/repo", teams: [],
  panes: [
    { id: "p", name: "Agent", agentType: "test", cwd: "/branch", branch: "feature" },
    { id: "q", name: "Other", agentType: "test", cwd: "/branch" },
    { id: "r", name: "Main", agentType: "test", cwd: "/repo" },
  ],
};

const PLACES: ProjectPlace[] = [{ id: "branch#1", cwd: "/branch", branch: "feature" }, { id: "repo#1", cwd: "/repo" }];

const button = (text: string) => present(
  Array.from(document.querySelectorAll("button")).find((item) =>
    item.getAttribute("aria-label") === text || item.textContent?.trim() === text),
  text,
);
const click = async (label: string) => act(async () => button(label).click());
const view = () => document.querySelector<HTMLElement>("[data-terminal]");

function mount() {
  const host = createFakeHost({ manifest: fakeManifest("keepdeck.terminal") });
  const closed: string[] = [];
  let serial = 0;
  const spawn = vi.fn<NonNullable<PluginSessions["spawnTerminal"]>>(async () => {
    const id = String(++serial);
    return { id, stop: vi.fn(), close: async () => { closed.push(id); } };
  });
  host.ctx.services.sessions.spawnTerminal = spawn;
  host.ctx.ui.TerminalView = ({ terminal, cwd, input, autoFocus }) => (
    <div data-terminal={terminal} data-cwd={cwd} data-input={input} data-focus={autoFocus} />
  );
  void plugin.activate(host.ctx);
  const tab = host.views[0];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const views = new Map<string, ViewInstance>();
  let current: ViewInstance | undefined;
  const hide = () => current?.update({ place: "hidden" });
  const render = (project = defaultProject, pane: string | null = "p", interactive = true, places = PLACES) => act(() => {
    const facts = { place: "panel" as const, project, selectedPaneId: pane, interactive, places };
    const previous = views.get(project.instance);
    if (previous !== current) hide();
    const view = previous ?? tab.create(facts);
    if (previous) view.update(facts);
    current = view;
    views.set(project.instance, view);
    root.render(<view.Component />);
  });
  cleanup = () => act(() => {
    root.unmount();
    for (const view of views.values()) view.dispose();
  });
  render();
  return { host, spawn, closed, render, hide };
}

let cleanup: () => void;
afterEach(() => {
  cleanup();
  void plugin.deactivate?.();
  document.body.replaceChildren();
});

it("starts on demand, pins each starting folder and keeps the selected terminal through remounts", async () => {
  const { spawn, render, closed } = mount();
  expect(spawn).not.toHaveBeenCalled();
  await click("New Terminal");
  expect(view()?.dataset).toMatchObject({ cwd: "/branch", terminal: "1", input: "true", focus: "true" });
  render(defaultProject, "r");
  expect(view()?.dataset.cwd).toBe("/branch");
  await click("New Terminal");
  expect(view()?.dataset.cwd).toBe("/repo");
  await click("Shell 1");
  await click("Expand session");
  expect(document.querySelector<HTMLElement>(".shells__controls")?.hidden).toBe(true);
  await click("Show list");
  await click("Close terminal");
  render({ ...defaultProject, instance: "two" });
  expect(view()).toBeNull();
  await click("New Terminal");
  expect(document.querySelector(".shells__confirm")).toBeNull();
  render();
  expect(view()?.dataset).toMatchObject({ terminal: "1", focus: "false" });
  expect(closed).toEqual([]);
  expect(spawn).toHaveBeenCalledTimes(3);
});

it("retains the shell and layout without restoring focus on reveal or modal dismissal", async () => {
  const { spawn, render, closed, hide } = mount();
  await click("New Terminal");
  await click("Expand session");
  act(hide);
  expect(view()).toBeNull();
  render();
  expect(view()?.dataset).toMatchObject({ terminal: "1", input: "true", focus: "false" });
  expect(document.querySelector<HTMLElement>(".shells__controls")?.hidden).toBe(true);
  const restored = view();
  await click("Close terminal");
  render(defaultProject, "p", false);
  expect(view()?.dataset.input).toBe("false");
  render();
  expect(view()).toBe(restored);
  expect(document.querySelector(".shells__confirm")).toBeNull();
  expect(view()?.dataset).toMatchObject({ input: "true", focus: "false" });
  expect(spawn).toHaveBeenCalledOnce();
  expect(closed).toEqual([]);
});

it.each(["leave", "cancel", "expanded", "neighbor"])("does not steal focus when a shell opens after %s", async (action) => {
  const { spawn } = mount();
  let ready!: () => void;
  spawn.mockImplementationOnce(() => new Promise((resolve) => {
    ready = () => resolve({ id: "late", stop: async () => {}, close: async () => {} });
  }));
  await click("New Terminal");
  if (action === "neighbor") await click("New Terminal");
  if (action === "expanded") await click("Expand session");
  if (action !== "leave") {
    await click("Close terminal");
    await click(action === "neighbor" ? "Close" : "Cancel");
    expect(document.activeElement).toBe(button(action === "expanded" ? "Close terminal" : "Shell 1"));
    if (action === "expanded") await click("Show list");
  }
  const agent = document.body.appendChild(document.createElement("textarea"));
  act(() => agent.focus());
  await act(async () => ready());
  expect(view()?.dataset.focus).toBe("false");
  await click("Shell 1");
  expect(view()?.dataset.focus).toBe("true");
});

it("confirms inline, preserves the view on Escape and closes an exited shell immediately", async () => {
  const { closed, spawn } = mount();
  await click("New Terminal");
  const original = view();
  await click("Close terminal");
  expect(document.querySelector("dialog, [role=dialog]")).toBeNull();
  expect(document.activeElement).toBe(button("Cancel"));
  expect(view()).toBe(original);
  act(() => { button("Cancel").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
  expect(document.querySelector(".shells__confirm")).toBeNull();
  expect(closed).toEqual([]);
  await click("Close terminal");
  await click("Close");
  expect(closed).toEqual(["1"]);
  expect(document.activeElement).toBe(button("New Terminal"));
  await click("New Terminal");
  act(() => spawn.mock.calls[1][1](7));
  expect(view()?.dataset).toMatchObject({ terminal: "2", input: "false" });
  expect(document.body.textContent).toContain("exit 7");
  await click("Close terminal");
  expect(closed).toEqual(["1", "2"]);
});

it("retires the right lifetime on project close and releases the rest on disable", async () => {
  const { host, closed, render } = mount();
  await click("New Terminal");
  render({ ...defaultProject, instance: "two" });
  await click("New Terminal");
  act(() => host.fire.projectClosed({ project: defaultProject }));
  expect(closed).toEqual(["1"]);
  expect(view()?.dataset.terminal).toBe("2");
  act(() => { void plugin.deactivate?.(); });
  expect(closed).toEqual(["1", "2"]);
});

it("starts only in a folder the person chose, and forgets the choice once it is detached", async () => {
  const { spawn, render, hide } = mount();
  const several = { ...defaultProject, instance: "several", cwd: undefined, panes: [] };
  const a = { id: "A#1", cwd: "/A" }, b = { id: "B#1", cwd: "/B" };
  const show = (...places: ProjectPlace[]) => render(several, null, true, places);
  const start = () => button("New Terminal") as HTMLButtonElement;
  show(a, b);
  expect(start().disabled).toBe(true);
  act(() => present(pickerNamed("Start in"), "the picker").click());
  await act(async () => present(Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'))
    .find((option) => option.textContent === "B"), "B").click());
  act(hide);
  show(b, a);
  await click("New Terminal");
  expect(spawn.mock.calls.map(([options]) => options)).toMatchObject([{ cwd: "/B", place: "B#1" }]);
  // Detached and attached again while the tab was hidden.
  act(hide);
  show(a, { ...b, id: "B#2" });
  expect(start().disabled).toBe(true);
  expect(spawn).toHaveBeenCalledOnce();
});
