// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ViewInstance, VisibleView, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { RunPreset, RunSession } from "../domain";
import { inertViewPorts } from "../runPorts.test-support";
import { createRunView } from "./RunTab";
import { present } from "@keepdeck/plugin-api/testing";

const workspace: WorkspaceSnapshot = {
  id: "ws-1",
  instance: "instance-1",
  name: "app",
  cwd: "/repo",
  panes: [
    { id: "pane-1", name: "a", cwd: "/wt/a", branch: "kd/a", agentType: "x" },
    { id: "pane-2", name: "b", cwd: "/wt/b", branch: "kd/b", agentType: "x" },
  ],
  teams: [],
};

const PLACES = [
  { id: "a#1", cwd: "/wt/a", branch: "kd/a" },
  { id: "b#1", cwd: "/wt/b", branch: "kd/b" },
  { id: "repo#1", cwd: "/repo" },
];

const panel = (selectedPaneId = "pane-2"): VisibleView => ({
  place: "panel", interactive: true, workspace, selectedPaneId, places: PLACES,
});
let view: ViewInstance | undefined;

const PRESETS: RunPreset[] = [
  { id: "run-1", name: "Dev", command: "pnpm dev" },
  { id: "run-2", name: "Tests", command: "pnpm test" },
];

const running = (over: Partial<RunSession> = {}): RunSession => ({
  id: "s1",
  workspace,
  name: "Dev",
  presetId: "run-1",
  command: "pnpm dev",
  worktree: "/wt/b",
  place: "b#1",
  branch: "kd/b",
  port: 17_040,
  status: { kind: "running" },
  terminal: "12",
  ...over,
});

function makeManager() {
  const manager = {
    sessions: [] as RunSession[],
    launchRun: vi.fn(async () => "rs-9"),
    stopRun: vi.fn(),
    restartRun: vi.fn(async () => {}),
    removeRun: vi.fn(),
    removeDeadRunsFor: vi.fn(),
    getSessions: vi.fn((): RunSession[] => manager.sessions),
    subscribe: vi.fn(() => () => {}),
  };
  return manager;
}

const kv = { get: vi.fn(), set: vi.fn(async () => {}), delete: vi.fn(async () => {}) };
// The plugin's effective settings values — per-test mutable (the Open in
// describe swaps the app list).
let settingsBag: Record<string, unknown> = {};
const openPathWith = vi.fn(async (_path: string, _application: string) => {});
const ctx = inertViewPorts({
  storage: { workspace: vi.fn(() => kv) },
  events: { onDeckChanged: vi.fn(() => ({ dispose: vi.fn() })) },
  services: { opener: { openPathWith } },
  settings: {
    read: vi.fn(async () => settingsBag),
    onChange: vi.fn(() => ({ dispose: vi.fn() })),
  },
  log: { warn: vi.fn() },
});

function type(el: HTMLTextAreaElement | HTMLInputElement, text: string) {
  const set = present(present(Object.getOwnPropertyDescriptor(
    Object.getPrototypeOf(el),
    "value",
  ), "the value setter").set, "the set");
  act(() => {
    set.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const button = (label: string) =>
  document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
const byText = (text: string) =>
  Array.from(document.querySelectorAll("button")).find(
    (b) => b.textContent === text,
  );

let host: HTMLElement;
let root: Root;
let manager: ReturnType<typeof makeManager>;
let renderTab: (selectedPaneId?: string) => Promise<void>;

beforeEach(() => {
  vi.clearAllMocks();
  kv.get.mockResolvedValue([]);
  settingsBag = {};
  manager = makeManager();
  const runtime = { manager, ctx };
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  renderTab = async (selectedPaneId = "pane-2") => {
    await act(async () => {
      if (view) view.update(panel(selectedPaneId));
      else view = createRunView(panel(selectedPaneId), runtime);
      root.render(<view.Component />);
    });
  };
});

afterEach(() => {
  act(() => root.unmount());
  view?.dispose();
  view = undefined;
  host.remove();
});

describe("RunTab — the merged Commands list", () => {
  const mount = async (presets: RunPreset[], selectedPaneId = "pane-2") => {
    kv.get.mockResolvedValue(presets);
    await renderTab(selectedPaneId);
  };

  it("every command gets a row; the idle glyph launches in the current target", async () => {
    await mount(PRESETS);
    const names = [...document.querySelectorAll(".run__cmd-name")].map(
      (n) => n.textContent,
    );
    expect(names).toEqual(["Dev", "Tests"]);

    await act(async () => present(button("Run: Dev"), "Run Dev").click());
    expect(manager.launchRun).toHaveBeenCalledWith(
      workspace,
      { worktree: "/wt/b", place: "b#1", branch: "kd/b" },
      { presetId: "run-1", command: "pnpm dev", name: "Dev" },
    );
  });

  it("a session in the CURRENT target fuses into its command's row", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);

    // One row for Dev — no separate sessions list.
    expect(document.querySelectorAll(".run__cmd").length).toBe(2);
    expect(document.body.textContent).toContain(":17040");
    // The stop sits BESIDE the status dot, at rest — not behind hover.
    const live = present(document.querySelector(".run__g--live"), "the .run__g--live element");
    expect(live.querySelector(".run__dot--running")).not.toBeNull();
    expect(live.contains(button("Stop: Dev"))).toBe(true);
    act(() => present(button("Stop: Dev"), "the button with text \"Stop: Dev\"").click());
    expect(manager.stopRun).toHaveBeenCalledWith("s1");
    // No idle Run action — the command already runs here.
    expect(button("Run: Dev")).toBeNull();
  });

  it("a stopping row shows only the status dot — no control until it lands", async () => {
    manager.sessions = [running({ status: { kind: "stopping" } })];
    await mount(PRESETS);
    expect(document.querySelector(".run__dot--stopping")).not.toBeNull();
    expect(button("Stop: Dev")).toBeNull();
    expect(button("Run: Dev")).toBeNull();
    // The caption's Stop is gone too — the kill is already in flight.
    expect(button("Stop Dev")).toBeNull();
  });

  it("an instance in ANOTHER target indents as a child row with its own controls", async () => {
    manager.sessions = [
      running({ worktree: "/wt/a", place: "a#1", branch: "kd/a", status: { kind: "exited", code: 1 } }),
    ];
    await mount(PRESETS); // current target = /wt/b

    const child = present(document.querySelector(".run__cmd--child"), "the .run__cmd--child element");
    expect(child.textContent).toContain("kd/a");
    expect(child.textContent).toContain("exit 1");
    // The parent row still offers launching HERE.
    expect(button("Run: Dev")).not.toBeNull();
    // The child's glyph re-runs in ITS target — with the preset's CURRENT
    // command (the manager replaces the dead session for that target).
    await act(async () => present(button("Run again: Dev (kd/a)"), "Run Dev again in kd/a").click());
    expect(manager.launchRun).toHaveBeenCalledWith(
      workspace,
      { worktree: "/wt/a", place: "a#1", branch: "kd/a" },
      { presetId: "run-1", command: "pnpm dev", name: "Dev" },
    );
    expect(manager.restartRun).not.toHaveBeenCalled();
    act(() => present(button("Remove run Dev in kd/a"), "the button with text \"Remove run Dev in kd/a\"").click());
    expect(manager.removeRun).toHaveBeenCalledWith("s1");
  });

  it("Run again relaunches with the preset's CURRENT command, not the snapshot", async () => {
    manager.sessions = [
      running({ command: "pnpm dev --old", status: { kind: "exited", code: 1 } }),
    ];
    await mount(PRESETS);
    expect(document.body.textContent).toContain("exit 1");
    await act(async () => present(button("Run again: Dev"), "Run Dev again").click());
    // The edited preset command wins over the dead session's snapshot.
    expect(manager.launchRun).toHaveBeenCalledWith(
      workspace,
      { worktree: "/wt/b", place: "b#1", branch: "kd/b" },
      { presetId: "run-1", command: "pnpm dev", name: "Dev" },
    );
    expect(manager.restartRun).not.toHaveBeenCalled();
  });

  it("the caption's ✕ hides the log; picking a row brings it back", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    expect(document.querySelector(".run__logbox")).not.toBeNull();

    act(() => present(button("Hide the log"), "the button with text \"Hide the log\"").click());
    expect(document.querySelector(".run__logbox")).toBeNull();

    act(() => present(document.querySelector<HTMLElement>(".run__cmd"), "the .run__cmd element").click());
    expect(host.querySelector<HTMLElement>(".terminal-view-of")?.dataset)
      .toMatchObject({ terminal: "12", input: "true", autofocus: "false" });
  });

  it("an orphan session (its command was deleted) keeps a row with Remove only", async () => {
    manager.sessions = [running({ presetId: "run-9", name: "old dev" })];
    await mount(PRESETS);
    expect(document.body.textContent).toContain("old dev");
    expect(button("Edit preset old dev")).toBeNull();
    act(() => present(button("Remove run old dev"), "the button with text \"Remove run old dev\"").click());
    expect(manager.removeRun).toHaveBeenCalledWith("s1");
  });

  it("the log caption names whose output is shown", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    const cap = present(document.querySelector(".kd-terminal-caption"), "the .kd-terminal-caption element");
    expect(cap.textContent).toContain("Dev");
    expect(cap.textContent).toContain("kd/b");
    expect(cap.textContent).toContain(":17040");
  });

  it("the log caption offers Stop while the session runs — and only then", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    const stop = present(button("Stop Dev"), "the button with text \"Stop Dev\"");
    expect(present(document.querySelector(".kd-terminal-caption"), "the .kd-terminal-caption element").contains(stop)).toBe(true);
    act(() => stop.click());
    expect(manager.stopRun).toHaveBeenCalledWith("s1");

    manager.sessions = [running({ status: { kind: "exited", code: 0 } })];
    await mount(PRESETS);
    expect(button("Stop Dev")).toBeNull();
    expect(button("Hide the log")).not.toBeNull();
  });

  it("expands the log in place and keeps the command draft when the list returns", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    const config = present(host.querySelector<HTMLElement>(".run__config"), "the command list");
    const terminal = present(host.querySelector(".terminal-view-of"), "the terminal");
    act(() => present(button("Add command"), "Add command").click());
    type(present(host.querySelector("textarea"), "the draft"), "pnpm preview");
    act(() => present(button("Expand log"), "Expand log").click());
    expect(config.hidden).toBe(true);
    expect(host.querySelector(".terminal-view-of")).toBe(terminal);
    act(() => present(button("Show list"), "Show list").click());
    expect(config.hidden).toBe(false);
    expect(host.querySelector("textarea")?.value).toBe("pnpm preview");
    expect(host.querySelector(".terminal-view-of")).toBe(terminal);
  });

  it("restarts the shown run in its own worktree with the latest preset", async () => {
    manager.sessions = [
      running({ command: "pnpm dev --old", worktree: "/wt/a", place: "a#1", branch: "kd/a" }),
      running({ id: "s2", name: "Tests", presetId: "run-2" }),
    ];
    await mount(PRESETS);
    act(() => present(host.querySelector<HTMLElement>(".run__cmd--child"), "the other worktree").click());
    await act(async () => present(button("Restart Dev"), "Restart Dev").click());
    expect(manager.restartRun).toHaveBeenCalledWith("s1", PRESETS[0]);
    expect(manager.launchRun).not.toHaveBeenCalled();
  });

  it("offers a detached folder's run only through a new choice of the folder", async () => {
    const folders = { ...workspace, cwd: undefined, panes: [] };
    const show = (...places: NonNullable<VisibleView["places"]>) => act(async () => {
      present(view, "the Run view").update({ ...panel(), workspace: folders, selectedPaneId: null, places });
    });
    const a = { id: "A#1", cwd: "/A" }, b = { id: "B#1", cwd: "/B" };
    const run = (name: string) => present(button(name), name);
    const choose = async (path: string) => {
      act(() => present(pickerNamed("Run in"), "the picker").click());
      await act(async () => present(Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'))
        .find((option) => option.textContent === path), path).click());
    };
    manager.sessions = [running({ worktree: "/A", place: a.id, branch: undefined, status: { kind: "exited", code: 0 } })];
    await mount(PRESETS);

    // Nothing is chosen for the person, in either order.
    await show(b, a);
    expect(document.querySelector(".run__cmds")).toBeNull();
    await choose("B");
    await show(a, b);
    await act(async () => run("Run: Dev").click());
    expect(manager.launchRun).toHaveBeenLastCalledWith(expect.anything(), { worktree: "/B", place: b.id }, expect.anything());
    expect(run("Restart Dev").disabled).toBe(false);
    expect(run("Run again: Dev (A)").disabled).toBe(false);

    await show(b);
    expect(run("Restart Dev").disabled).toBe(true);
    expect(run("Run again: Dev (A)").disabled).toBe(true);
    const again = { id: "A#2", cwd: "/A" };
    await show(again, b);
    expect(run("Restart Dev").disabled).toBe(true);
    await choose("A");
    await act(async () => run("Run again: Dev").click());
    expect(manager.launchRun).toHaveBeenLastCalledWith(expect.anything(), { worktree: "/A", place: again.id }, expect.anything());
    expect(manager.restartRun).not.toHaveBeenCalled();
  });

  it("restores the draft and the picked live terminal without taking focus", async () => {
    manager.sessions = [running(), running({ id: "s2", terminal: "13", name: "Tests", presetId: "run-2" })];
    await mount(PRESETS);
    const instance = present(view, "the Run view");
    const log = () => present(host.querySelector<HTMLElement>(".terminal-view-of"), "the log");
    const command = () => present(host.querySelector<HTMLTextAreaElement>(".run__command"), "the draft");
    act(() => present(host.querySelector<HTMLElement>(".run__cmd"), "Dev").click());
    act(() => present(button("Add command"), "add").click());
    type(command(), "cargo check");
    act(() => present(button("Expand log"), "expand").click());
    const first = log();
    expect(first.dataset).toMatchObject({ terminal: "12", input: "true", autofocus: "false" });
    await act(async () => {
      instance.update({ place: "hidden" });
      instance.update(panel());
    });
    expect(log()).not.toBe(first);
    act(() => present(button("Show list"), "return to list").click());
    expect(log().dataset).toMatchObject({ terminal: "12", input: "true", autofocus: "false" });
    expect(command().value).toBe("cargo check");
    expect(document.activeElement).not.toBe(command());
    act(() => instance.update({ place: "hidden" }));
    expect(host.querySelector(".terminal-view-of")).toBeNull();
    act(() => root.render(null));
    await mount(PRESETS);
    expect(log().dataset).toMatchObject({ terminal: "12", input: "true", autofocus: "false" });
    expect(command().value).toBe("cargo check");
    expect(manager.launchRun).not.toHaveBeenCalled();
    expect(manager.restartRun).not.toHaveBeenCalled();
    expect(manager.stopRun).not.toHaveBeenCalled();
  });

  it("suspends input behind a modal and restores it without taking focus, including after restart", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    const instance = present(view, "the Run view");
    const log = () => present(host.querySelector<HTMLElement>(".terminal-view-of"), "the log").dataset;
    act(() => instance.update({ ...panel(), interactive: false }));
    expect(log()).toMatchObject({ terminal: "12", input: "false", autofocus: "false" });
    act(() => instance.update(panel()));
    expect(log()).toMatchObject({ terminal: "12", input: "true", autofocus: "false" });

    act(() => present(button("Restart Dev"), "restart").click());
    manager.sessions = [running({ terminal: null })];
    await renderTab();
    expect(host.querySelector(".terminal-view-of")).toBeNull();
    manager.sessions = [running({ terminal: "14" })];
    await renderTab();
    expect(log()).toMatchObject({ terminal: "14", input: "true", autofocus: "false" });
  });

  it("waits for presets before saving a restored draft or restarting a run", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    act(() => present(button("Add command"), "add").click());
    type(present(host.querySelector("textarea"), "draft"), "make");
    act(() => present(view, "Run view").update({ place: "hidden" }));
    let load = () => {};
    const pending = new Promise<RunPreset[]>((resolve) => { load = () => resolve(PRESETS); });
    kv.get.mockImplementation((key: string) => key === "presets" ? pending : Promise.resolve(undefined));
    await renderTab();
    expect(present(byText("Add"), "save draft").disabled).toBe(true);
    expect(button("Restart Dev")).toBeNull();
    expect(kv.set).not.toHaveBeenCalled();
    await act(async () => load());
    expect(button("Restart Dev")).not.toBeNull();
    act(() => present(byText("Add"), "save draft").click());
    expect(kv.set).toHaveBeenCalledWith("presets", [...PRESETS, { id: "run-3", name: "make", command: "make" }]);
  });

  it("the header + opens the form ABOVE the list; Add saves without launching", async () => {
    await mount(PRESETS);
    expect(document.querySelector(".run__form")).toBeNull();

    act(() => present(button("Add command"), "the button with text \"Add command\"").click());
    const form = present(document.querySelector(".run__form"), "the .run__form element");
    const list = present(document.querySelector(".run__cmds"), "the .run__cmds element");
    expect(
      form.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    type(
      present(document.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Command to run"]',
      ), "the textarea[aria-label=\"Command to run\"] element"),
      "pnpm worker",
    );
    act(() => present(byText("Add"), "the element with text \"Add\"").click());
    expect(kv.set).toHaveBeenCalledWith("presets", [
      ...PRESETS,
      { id: "run-3", name: "pnpm worker", command: "pnpm worker" },
    ]);
    expect(manager.launchRun).not.toHaveBeenCalled();
    expect(document.querySelector(".run__form")).toBeNull();
  });

  it("✎ opens the form loaded; Save rewrites in place; ✕ deletes the command", async () => {
    await mount(PRESETS);
    act(() => present(button("Edit preset Dev"), "the button with text \"Edit preset Dev\"").click());
    const field = present(document.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Command to run"]',
    ), "the textarea[aria-label=\"Command to run\"] element");
    expect(field.value).toBe("pnpm dev");
    type(field, "pnpm install\npnpm tauri dev");
    act(() => present(byText("Save"), "the element with text \"Save\"").click());
    expect(kv.set).toHaveBeenCalledWith("presets", [
      { id: "run-1", name: "Dev", command: "pnpm install\npnpm tauri dev" },
      PRESETS[1],
    ]);

    act(() => present(button("Delete preset Tests"), "the button with text \"Delete preset Tests\"").click());
    // Dead sessions of the deleted command are swept — without this a
    // same-named orphan row made the delete look like it didn't work.
    expect(manager.removeDeadRunsFor).toHaveBeenCalledWith(workspace, "run-2");
    expect(kv.set).toHaveBeenLastCalledWith(
      "presets",
      expect.not.arrayContaining([expect.objectContaining({ id: "run-2" })]),
    );
  });

  it("empty state invites the first command", async () => {
    await mount([]);
    expect(document.body.textContent).toContain("No run commands yet");
  });
});

describe("RunTab — target follows the highlighted pane", () => {
  const target = () =>
    present(pickerNamed("Run in"), "the target's picker");

  it("re-highlighting another worktree pane moves the target (the ▶ flow)", async () => {
    await renderTab("pane-1");
    expect(target().textContent).toBe("kd/a");
    await renderTab("pane-2");
    expect(target().textContent).toBe("kd/b");
  });

  it("a manual pick survives re-renders that do NOT change the highlight", async () => {
    await renderTab("pane-1");
    act(() => target().click());
    act(() =>
      present(Array.from(
        document.querySelectorAll<HTMLButtonElement>('[role="option"]'),
      )
        .find((o) => o.textContent === "Workspace folder"), "the matching item")
        .click(),
    );
    expect(target().textContent).toBe("Workspace folder");
    act(() => present(view, "the Run view").update({ place: "hidden" }));
    await renderTab("pane-1"); // same highlight → the manual pick holds
    expect(target().textContent).toBe("Workspace folder");
  });

  it("shows the target list above the open log and picks from its portal", async () => {
    manager.sessions = [running()];
    await renderTab("pane-2");

    const config = present(document.querySelector<HTMLElement>(".run__config"), "the .run__config element");
    expect(document.querySelector(".run__logbox")).not.toBeNull();
    act(() => target().click());

    const listbox = present(document.querySelector<HTMLElement>('[role="listbox"]'), "the [role=\"listbox\"] element");
    expect(document.body.contains(listbox)).toBe(true);
    expect(config.contains(listbox)).toBe(false);
    const workspaceOption = present([...listbox.querySelectorAll<HTMLButtonElement>(
      '[role="option"]',
    )].find((option) => option.textContent === "Workspace folder"), "the matching item");

    act(() => {
      workspaceOption.dispatchEvent(
        new Event("pointerdown", { bubbles: true }),
      );
    });
    expect(document.querySelector('[role="listbox"]')).toBe(listbox);
    act(() => workspaceOption.click());

    expect(target().textContent).toBe("Workspace folder");
    expect(document.querySelector('[role="listbox"]')).toBeNull();
    expect(document.querySelector(".run__logbox")).not.toBeNull();
  });
});

describe("RunTab — Open in", () => {
  beforeEach(() => {
    // The settings-sourced application list (Settings → Run).
    settingsBag = { openApps: ["Visual Studio Code", "IntelliJ IDEA"] };
  });

  const row = () => document.querySelector<HTMLElement>(".run__open");

  it("logs an open the OS refuses, naming the app and the target", async () => {
    openPathWith.mockRejectedValueOnce({ code: 2 });
    await renderTab();
    await act(async () => present(byText("Open"), "the element with text \"Open\"").click());
    expect(ctx.log.warn).toHaveBeenCalledWith(
      'Open in Visual Studio Code failed for /wt/b: {"code":2}',
    );
  });

  it("opens the CURRENT target in the list's first app when nothing is picked", async () => {
    await renderTab(); // pane-2 highlighted → target /wt/b
    act(() => present(byText("Open"), "the element with text \"Open\"").click());
    expect(openPathWith).toHaveBeenCalledWith(
      "/wt/b",
      "Visual Studio Code",
    );
  });

  it("a pick is written to the workspace slot and used on open", async () => {
    await renderTab();
    act(() =>
      present(present(row(), "the row").querySelector<HTMLButtonElement>(".dropdown__button"), "the .dropdown__button element").click(),
    );
    act(() => present(byText("IntelliJ IDEA"), "the element with text \"IntelliJ IDEA\"").click());
    expect(kv.set).toHaveBeenCalledWith("openApp", "IntelliJ IDEA");
    act(() => present(byText("Open"), "the element with text \"Open\"").click());
    expect(openPathWith).toHaveBeenCalledWith("/wt/b", "IntelliJ IDEA");
  });

  it("hydrates the stored pick from the workspace slot", async () => {
    kv.get.mockImplementation(async (key: unknown) =>
      key === "openApp" ? "IntelliJ IDEA" : [],
    );
    await renderTab();
    expect(present(present(row(), "the row").querySelector(".dropdown__label"), "the .dropdown__label element").textContent).toBe(
      "IntelliJ IDEA",
    );
  });

  it("a pick that LEFT the settings list falls back to the first app", async () => {
    kv.get.mockImplementation(async (key: unknown) =>
      key === "openApp" ? "Finder" : [],
    );
    await renderTab();
    expect(present(present(row(), "the row").querySelector(".dropdown__label"), "the .dropdown__label element").textContent).toBe(
      "Visual Studio Code",
    );
  });

  it("an emptied settings list hides the row entirely", async () => {
    settingsBag = { openApps: [] };
    await renderTab();
    expect(row()).toBeNull();
    expect(byText("Open")).toBeUndefined();
  });
});
