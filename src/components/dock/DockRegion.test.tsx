// @vitest-environment happy-dom
import { act, StrictMode, useRef, useState, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { STRIP_REVEAL_DWELL_MS, STRIP_REVEAL_GRACE_MS } from "../../presentation/stripReveal";
import type { ViewContribution, VisibleView } from "@keepdeck/plugin-api";
import { createPluginViews, type PluginViews } from "../../app/testing";
import { createContributionRegistry, type ContributionRegistry } from "../../plugins/registries/contributions";
import type { DockControls } from "../../presentation/dock";
import { createPaneInputFocusController } from "../../presentation/paneInputFocusController";
import { useDockNavigation } from "../../app/useDockNavigation";
import { DockRegion } from "./DockRegion";

vi.mock("../../app/runtimeContext", async (original) => ({
  ...await original<typeof import("../../app/runtimeContext")>(),
  ...(await import("../../app/runtimeContext.test-support")).runtimePartsModule({
    clipboard: { writeText: vi.fn() },
    plugins: { restartPlugin: vi.fn() },
    windowPointer: {
      pointerInWindow: async () => true,
      pointerOnWindow: async () => null,
    },
  }),
}));

const display = vi.fn();
let focus: ReturnType<typeof createPaneInputFocusController>;
let registry: ContributionRegistry<ViewContribution>;
let owner: PluginViews;
let workspaces: Set<string>;
const onOpenPreview = vi.fn();
const update = vi.fn();
const dispose = vi.fn();
const renderBody = vi.fn(() => <input />);
const create = vi.fn((_initial: VisibleView) => ({ Component: renderBody, update, dispose }));
const tool = { id: "one", label: "One", detachable: true, create };
const snapshot = vi.fn((instance: string, cwd: string) => ({
  id: "workspace", instance, cwd, name: "One", panes: [], teams: [],
}));

function Tools({ instance = "a", pinned = false, blocked = false, cwd = "/", pane = null, openTeamId = null, request }: {
  request?: object;
  instance?: string;
  pinned?: boolean;
  blocked?: boolean;
  cwd?: string;
  pane?: string | null;
  openTeamId?: string | null;
}) {
  const tools = useRef<DockControls>(null);
  useDockNavigation(focus, { tools, active: { id: instance }, selectedPaneId: pane });
  const [open, pin] = useState(pinned);
  const [selected, select] = useState<string | null>(null);
  const contributions = useSyncExternalStore(registry.subscribe, registry.list);
  return (
    <>
      <button className="dock-trigger" onClick={() => tools.current?.toggle()} />
      <button className="shortcut" onClick={() => tools.current?.shortcut()} />
      <button className="pin-shortcut" onClick={() => tools.current?.pin()} />
      <DockRegion
        key={instance}
        control={{ pinned: open, togglePin: () => pin(!open) }}
        tools={tools}
        request={request}
        blocked={blocked}
        onDisplay={display}
        tabs={{
          owner, contributions, crashes: [], selectedPaneId: pane, openTeamId, onOpenPreview,
          instance, snapshot: () => snapshot(instance, cwd),
        }}
        activeTab={selected}
        onSelectTab={select}
      />
    </>
  );
}

let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  focus = createPaneInputFocusController();
  vi.clearAllMocks();
  vi.useFakeTimers();
  registry = createContributionRegistry();
  workspaces = new Set(["a", "b"]);
  owner = createPluginViews(registry, (instance) => workspaces.has(instance), vi.fn(), () => undefined);
  registry.add("p", tool);
  document.body.innerHTML = "<textarea></textarea><main></main>";
  root = createRoot(present(document.querySelector("main"), "app"));
  act(() => root.render(<Tools />));
});
afterEach(() => {
  act(() => root.unmount());
  registry.removeAllFor("p");
  vi.useRealTimers();
});

const get = (s: string) => present(document.querySelector<HTMLElement>(s), s);
const move = (s: string) => act(() => { get(s).dispatchEvent(pointerEvent("pointermove")); });
const click = (s: string) => act(() => get(s).click());
const wait = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });
const hover = () => {
  move(".dock-edge");
  wait(STRIP_REVEAL_DWELL_MS);
  move(".dock__bar");
};

it("opens from the edge on hover but only from Tools on click", () => {
  move(".dock-edge");
  wait(STRIP_REVEAL_DWELL_MS - 1);
  move(".dock-trigger");
  wait(STRIP_REVEAL_DWELL_MS);
  expect(create).not.toHaveBeenCalled();
  click(".dock-trigger");
  expect(display).toHaveBeenLastCalledWith("panel");
  click(".dock-trigger");
  move("textarea");
  move(".dock-trigger");
  wait(STRIP_REVEAL_DWELL_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
});

it("uncovers even one pixel of a chosen pane, only on navigation and without forgetting Pin", () => {
  act(() => root.render(<Tools pane="chosen" />));
  click(".dock-trigger");
  const main = get("main");
  main.insertAdjacentHTML("beforeend", '<div class="deck__workspace"><section class="pane" data-pane-id="chosen"></section></div>');
  main.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 500);
  // Mid-slide: use the resting edge at 600, excluding the handle and shadow.
  get(".dock").getBoundingClientRect = () => new DOMRect(900, 0, 400, 500);
  const pane = get(".pane");
  pane.getBoundingClientRect = () => new DOMRect(100, 0, 500, 300);
  const navigate = () => act(() => focus.requestFocus("chosen", { workspaceId: "a" }));
  navigate();
  expect(display).toHaveBeenLastCalledWith("panel");
  pane.getBoundingClientRect = () => new DOMRect(100, 0, 501, 300);
  act(() => focus.requestFocus("chosen"));
  act(() => focus.requestFocus("chosen", { workspaceId: "b" }));
  act(() => focus.requestFocus("another", { workspaceId: "a" }));
  expect(display).toHaveBeenLastCalledWith("panel");
  navigate();
  expect(display).toHaveBeenLastCalledWith("hidden");
  hover();
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("true");

  pane.getBoundingClientRect = () => new DOMRect(100, 0, 200, 300);
  click(".dock__actions [aria-expanded]");
  navigate();
  expect(display).toHaveBeenLastCalledWith("hidden");
  click(".pin-shortcut");
  expect(display).toHaveBeenLastCalledWith("panel");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
});

it("measures the arriving workspace once and never replays navigation on a later visit", () => {
  click(".dock-trigger");
  const main = get("main");
  main.insertAdjacentHTML("beforeend", '<div class="deck__workspace"><section class="pane" data-pane-id="other"></section></div>');
  const boxes = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.matches(".dock")) return new DOMRect(600, 0, 400, 500);
    if (this.matches(".pane")) return new DOMRect(500, 0, 500, 500);
    return new DOMRect(0, 0, 1000, 500);
  });
  try {
    act(() => {
      root.render(<Tools instance="b" pane="other" />);
      focus.requestFocus("other", { workspaceId: "b" });
    });
    expect(display).toHaveBeenLastCalledWith("hidden");
    act(() => root.render(<Tools />));
    act(() => root.render(<Tools instance="b" pane="other" />));
    expect(display).toHaveBeenLastCalledWith("panel");
  } finally {
    boxes.mockRestore();
  }
});

it("keeps an explicit unpinned panel until an outside press, but releases it on unpin", () => {
  click(".shortcut");
  const input = get("input");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
  move(".dock__bar");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  act(() => { get("textarea").dispatchEvent(pointerEvent("pointerdown")); });
  expect(display).toHaveBeenLastCalledWith("hidden");
  click(".shortcut");
  act(() => input.focus());
  click(".pin-shortcut");
  expect(document.activeElement).toBe(input);
  act(() => get("textarea").focus());
  click(".pin-shortcut");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
  expect(get("input")).toBe(input);
});

it("opens and inverts the remembered pin, giving a newly unpinned panel time to be entered", () => {
  click(".pin-shortcut");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("true");
  click(".shortcut");
  expect(display).toHaveBeenLastCalledWith("hidden");
  click(".pin-shortcut");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
  move(".dock__bar");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
});

it("hides a preview on ⌘J and preserves a hidden pin across a temporary edge preview", () => {
  hover();
  click(".shortcut");
  expect(display).toHaveBeenLastCalledWith("hidden");
  move("textarea");
  click(".pin-shortcut");
  click(".shortcut");
  hover();
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
  click(".shortcut");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("true");
});

it("keeps a plugin's portaled list inside the preview", () => {
  hover();
  get("input").setAttribute("aria-controls", "choices");
  document.body.insertAdjacentHTML("beforeend", '<div id="choices" role="listbox"><div role="option"></div></div>');
  move("[role=option]");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
});

it("resizing a preview does not pin it or replace a plugin's document", () => {
  const terminal = get("textarea");
  terminal.focus();
  hover();
  expect(document.activeElement).toBe(terminal);
  const plugin = get("input");
  click(".dock__actions [aria-expanded]");
  expect(display).toHaveBeenLastCalledWith("expanded");
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
  click(".dock__pin");
  click(".dock__actions [aria-expanded]");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  move(".dock__bar");
  click(".dock__actions [aria-expanded]");
  click(".dock__pin");
  expect(display).toHaveBeenLastCalledWith("expanded");
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  act(() => { get(".dock__actions [aria-expanded]").dispatchEvent(escape); });
  expect(escape.defaultPrevented).toBe(true);
  expect(display).toHaveBeenLastCalledWith("panel");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
  hover();
  expect(get("input")).toBe(plugin);
});

it("respects keyboard input in a plugin until the user returns to the terminal", () => {
  hover();
  act(() => get("input").focus());
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  act(() => { get("input").dispatchEvent(escape); });
  expect(escape.defaultPrevented).toBe(false);
  act(() => get("textarea").focus());
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
});

it("creates only the assigned tool after dwell and keeps hidden renderers quiet", () => {
  const other = vi.fn(() => ({ Component: () => "Two", update: vi.fn(), dispose: vi.fn() }));
  act(() => { registry.add("p", { id: "two", label: "Two", create: other }); });
  act(() => root.render(<Tools openTeamId="first" />));
  move(".dock-edge");
  wait(STRIP_REVEAL_DWELL_MS - 1);
  expect(create).not.toHaveBeenCalled();
  wait(1);
  expect(create).toHaveBeenCalledTimes(1);
  expect(create.mock.calls[0][0]).toMatchObject({ openTeamId: "first", selectedPaneId: null });
  expect(other).not.toHaveBeenCalled();
  const renders = renderBody.mock.calls.length;
  click("[role=tab]:last-child");
  expect(update.mock.calls).toEqual([[{ place: "hidden" }]]);
  expect(other).toHaveBeenCalledTimes(1);
  act(() => root.render(<Tools cwd="/next" pane="next" openTeamId="second" />));
  expect(renderBody).toHaveBeenCalledTimes(renders);
  expect(update).toHaveBeenCalledTimes(1);
  click("[role=tab]:first-child");
  expect(create).toHaveBeenCalledTimes(1);
  expect(update).toHaveBeenLastCalledWith(expect.objectContaining({
    place: "panel", openTeamId: "second", selectedPaneId: "next", workspace: expect.objectContaining({ cwd: "/next" }),
  }));
});

it("retains instances across StrictMode replay and workspace switches until each owner ends", () => {
  const show = (instance: string, blocked = false) => act(() => {
    root.render(<StrictMode><Tools pinned blocked={blocked} instance={instance} /></StrictMode>);
  });
  show("a", true);
  show("a", true);
  expect(create).toHaveBeenCalledTimes(1);
  expect(create.mock.calls[0][0]).toMatchObject({ place: "panel", interactive: false });
  expect(update).not.toHaveBeenCalled();
  show("a");
  show("b");
  show("a");
  expect(create.mock.calls.map(([initial]) => initial.workspace.instance)).toEqual(["a", "b"]);
  expect(update.mock.calls.map(([facts]) => facts.place)).toEqual(["panel", "hidden", "hidden", "panel"]);
  expect(dispose).not.toHaveBeenCalled();
  act(() => {
    workspaces.delete("b");
    owner.removeStale();
  });
  expect(dispose).toHaveBeenCalledTimes(1);
  act(() => {
    registry.removeAllFor("p");
    registry.add("p", tool);
  });
  expect(dispose).toHaveBeenCalledTimes(2);
  expect(create).toHaveBeenCalledTimes(3);
  act(() => registry.removeAllFor("p"));
  expect(dispose).toHaveBeenCalledTimes(3);
});

it("contains failures in creation, updates and cleanup to the affected instance", () => {
  const broken = vi.fn(() => { throw new Error("unavailable"); });
  act(() => { registry.add("p", { id: "two", label: "Two", create: broken }); });
  hover();
  update.mockImplementationOnce(() => { throw new Error("cannot hide"); });
  dispose.mockImplementationOnce(() => { throw new Error("cannot dispose"); });
  click("[role=tab]:last-child");
  expect(dispose).toHaveBeenCalledTimes(1);
  expect(get("[role=tabpanel]:not([hidden]) [role=alert]").textContent).toContain("unavailable");
  click("[role=tab]:first-child");
  expect(get("[role=tabpanel]:not([hidden]) [role=alert]").textContent).toContain("cannot hide");
  expect(broken).toHaveBeenCalledTimes(1);
  act(() => root.render(<Tools instance="b" />));
  hover();
  expect(get("input")).toBeTruthy();
  expect(dispose).toHaveBeenCalledTimes(1);
});

it("does no projection while hidden and keeps an explicit reveal unpinned until entry and exit", () => {
  act(() => root.render(<Tools cwd="/other" pane="p" />));
  expect(snapshot).not.toHaveBeenCalled();
  const request = registry.list()[0];
  const show = () => {
    act(() => root.render(<Tools request={request} />));
    act(() => root.render(<Tools />));
  };
  show();
  act(() => get("textarea").focus());
  show();
  expect(create).toHaveBeenCalledOnce();
  expect(update).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(get('[role=tab][aria-selected="true"]'));
  expect(get(".dock__pin").getAttribute("aria-pressed")).toBe("false");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("panel");
  move(".dock__bar");
  move("textarea");
  wait(STRIP_REVEAL_GRACE_MS);
  expect(display).toHaveBeenLastCalledWith("hidden");
  snapshot.mockClear();
  act(() => root.render(<Tools pane="next" />));
  expect(snapshot).not.toHaveBeenCalled();
  show();
  act(() => { get("textarea").dispatchEvent(pointerEvent("pointerdown")); });
  expect(display).toHaveBeenLastCalledWith("hidden");
  click(".shortcut");
  show();
  expect(display).toHaveBeenLastCalledWith("panel");
});

it("does not reattach another tool's document after a workspace round trip", () => {
  const frame = vi.fn(() => <iframe title="Two" />);
  const other = vi.fn(() => ({ Component: frame, update: vi.fn(), dispose: vi.fn() }));
  act(() => { registry.add("p", { id: "two", label: "Two", create: other }); });
  hover();
  click("[role=tab]:last-child");
  expect(get("iframe").title).toBe("Two");
  click("[role=tab]:first-child");
  const renders = frame.mock.calls.length;
  act(() => root.render(<Tools instance="b" />));
  expect(create).toHaveBeenCalledOnce();
  act(() => root.render(<Tools instance="a" />));
  hover();
  expect(get("input")).toBeTruthy();
  expect(document.querySelector("iframe")).toBeNull();
  expect(frame).toHaveBeenCalledTimes(renders);
  click("[role=tab]:last-child");
  expect(get("iframe").title).toBe("Two");
  expect(other).toHaveBeenCalledOnce();
});

it("validates the new address both before hiding and after the hidden callback", () => {
  hover();
  const createTwo = vi.fn(() => ({ Component: () => null, update: vi.fn(), dispose: vi.fn() }));
  const two = { id: "two", label: "Two", create: createTwo };
  let handle!: { dispose(): void };
  act(() => { handle = registry.add("p", two); });
  const request = {
    registration: registry.list()[1],
    facts: { place: "panel" as const, interactive: true, workspace: snapshot("a", "/"), selectedPaneId: null },
    onOpenPreview,
  };
  act(() => { handle.dispose(); owner.present(request); });
  expect(update).not.toHaveBeenCalled();
  act(() => { handle = registry.add("p", two); });
  update.mockImplementationOnce(() => handle.dispose());
  act(() => owner.present({ ...request, registration: registry.list()[1] }));
  expect(update).toHaveBeenCalledWith({ place: "hidden" });
  expect(createTwo).not.toHaveBeenCalled();
});

it("reselects Git after a manual switch to Files and a second identical reveal", () => {
  const git = vi.fn(() => ({ Component: () => "Changes", update: vi.fn(), dispose: vi.fn() }));
  act(() => {
    registry.removeAllFor("p");
    registry.add("files", { ...tool, label: "Files" });
    registry.add("git", { id: "changes", label: "Git", create: git });
  });
  const request = registry.list()[1];
  const showGit = () => {
    act(() => root.render(<Tools request={request} />));
    act(() => root.render(<Tools />));
    expect(get('[role=tab][aria-selected="true"]').textContent).toBe("Git");
  };
  showGit();
  click("[role=tab]:first-child");
  expect(get('[role=tab][aria-selected="true"]').textContent).toBe("Files");
  showGit();
  expect(git).toHaveBeenCalledOnce();
  expect(update.mock.calls).toEqual([[{ place: "hidden" }]]);
  act(() => {
    registry.removeAllFor("files");
    registry.removeAllFor("git");
  });
});
