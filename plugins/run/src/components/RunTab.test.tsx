// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ViewInstance, VisibleView, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { RunPreset, RunSession } from "../domain";
import { setRuntime } from "../runtime";
import { inertViewPorts, openerOf } from "../runPorts.test-support";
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

const panel = (selectedPaneId = "pane-2"): VisibleView => ({
  place: "panel", interactive: true, workspace, selectedPaneId,
});
let view: ViewInstance | undefined;
function renderTab(selectedPaneId: string) {
  if (view) view.update(panel(selectedPaneId));
  else view = createRunView(panel(selectedPaneId));
  return createElement(view.Component);
}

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
  branch: "kd/b",
  port: 17_040,
  status: { kind: "running" },
  terminal: "12",
  ...over,
});

// A fresh fake manager per test — the tab reads it back through the runtime
// holder, so no module mock is needed.
function makeManager() {
  const manager = {
    sessions: [] as RunSession[],
    launchRun: vi.fn(async () => "rs-9"),
    stopRun: vi.fn(),
    restartRun: vi.fn(async () => {}),
    removeRun: vi.fn(),
    removeDeadRunsFor: vi.fn(),
    cancelPendingOutside: vi.fn(),
    stopWorkspaceRuns: vi.fn(),
    stopAll: vi.fn(),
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
const opener = openerOf({
  openUrl: vi.fn(async () => {}),
  openPath: vi.fn(async () => {}),
  openPathWith,
});
const ctx = inertViewPorts({
  storage: { workspace: vi.fn(() => kv) },
  events: { onDeckChanged: vi.fn(() => ({ dispose: vi.fn() })) },
  services: { opener },
  settings: {
    read: vi.fn(async () => settingsBag),
    onChange: vi.fn(() => ({ dispose: vi.fn() })),
  },
  log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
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

describe("RunTab — the merged Commands list", () => {
  let host: HTMLElement;
  let root: Root;
  let manager: ReturnType<typeof makeManager>;

  const mount = async (presets: RunPreset[], selectedPaneId = "pane-2") => {
    kv.get.mockResolvedValue(presets);
    await act(async () => {
      root.render(
        renderTab(selectedPaneId),
      );
    });
    // Flush the async storage read (usePresets hydrates on mount).
    await act(async () => {});
  };

  beforeEach(() => {
    vi.clearAllMocks();
    manager = makeManager();
    setRuntime({ manager, ctx });
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    view?.dispose();
    view = undefined;
    setRuntime(null);
  });

  it("every command gets a row; the idle glyph launches in the current target", async () => {
    await mount(PRESETS);
    const names = [...document.querySelectorAll(".run__cmd-name")].map(
      (n) => n.textContent,
    );
    expect(names).toEqual(["Dev", "Tests"]);

    await act(async () => present(button("Run: Dev"), "the button with text \"Run: Dev\"").click());
    expect(manager.launchRun).toHaveBeenCalledWith(
      workspace,
      { worktree: "/wt/b", branch: "kd/b" },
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
      running({ worktree: "/wt/a", branch: "kd/a", status: { kind: "exited", code: 1 } }),
    ];
    await mount(PRESETS); // current target = /wt/b

    const child = present(document.querySelector(".run__cmd--child"), "the .run__cmd--child element");
    expect(child.textContent).toContain("kd/a");
    expect(child.textContent).toContain("exit 1");
    // The parent row still offers launching HERE.
    expect(button("Run: Dev")).not.toBeNull();
    // The child's glyph re-runs in ITS target — with the preset's CURRENT
    // command (the manager replaces the dead session for that target).
    await act(async () => present(button("Run again: Dev (kd/a)"), "the button with text \"Run again: Dev (kd/a)\"").click());
    expect(manager.launchRun).toHaveBeenCalledWith(
      workspace,
      { worktree: "/wt/a", branch: "kd/a" },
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
    await act(async () => present(button("Run again: Dev"), "the button with text \"Run again: Dev\"").click());
    // The edited preset command wins over the dead session's snapshot.
    expect(manager.launchRun).toHaveBeenCalledWith(
      workspace,
      { worktree: "/wt/b", branch: "kd/b" },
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
    expect(document.querySelector(".run__logbox")).not.toBeNull();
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
    const cap = present(document.querySelector(".run__logcap"), "the .run__logcap element");
    expect(cap.textContent).toContain("Dev");
    expect(cap.textContent).toContain("kd/b");
    expect(cap.textContent).toContain(":17040");
  });

  it("the log caption offers Stop while the session runs — and only then", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    const stop = present(button("Stop Dev"), "the button with text \"Stop Dev\"");
    expect(present(document.querySelector(".run__logcap"), "the .run__logcap element").contains(stop)).toBe(true);
    act(() => stop.click());
    expect(manager.stopRun).toHaveBeenCalledWith("s1");

    manager.sessions = [running({ status: { kind: "exited", code: 0 } })];
    await mount(PRESETS);
    expect(button("Stop Dev")).toBeNull();
    expect(button("Hide the log")).not.toBeNull();
  });

  it("the input toggle arms interactive input for a running session, and disarms on toggle-off", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);

    // Read-only until armed — no lit border, toggle not pressed.
    const toggle = present(button("Enable input for Dev"), "the button with text \"Enable input for Dev\"");
    expect(toggle).not.toBeNull();
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    expect(document.querySelector(".run__logbox--interactive")).toBeNull();

    act(() => toggle.click());
    expect(button("Disable input for Dev")).not.toBeNull();
    expect(button("Enable input for Dev")).toBeNull();
    expect(document.querySelector(".run__logbox--interactive")).not.toBeNull();

    act(() => present(button("Disable input for Dev"), "the button with text \"Disable input for Dev\"").click());
    expect(button("Enable input for Dev")).not.toBeNull();
    expect(document.querySelector(".run__logbox--interactive")).toBeNull();
  });

  it("lets the person's input reach the shown run's terminal only while it is armed and runs", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    const input = () => document.querySelector<HTMLElement>(".run__logbox .terminal-view-of")?.dataset.input;
    expect(input()).toBe("false");
    act(() => present(button("Enable input for Dev"), "the input toggle").click());
    expect(input()).toBe("true");
    // The run exits: its log stays, read-only.
    manager.sessions = [running({ status: { kind: "exited", code: 0 } })];
    await mount(PRESETS);
    expect(input()).toBe("false");
    expect(document.querySelector<HTMLElement>(".run__logbox .terminal-view-of")?.dataset.terminal).toBe("12");
  });

  it("restores the draft and picked terminal after hiding and remounting with fresh consent required", async () => {
    manager.sessions = [running(), running({ id: "s2", terminal: "13", name: "Tests", presetId: "run-2" })];
    await mount(PRESETS);
    const instance = present(view, "the Run view");
    const log = () => present(host.querySelector<HTMLElement>(".terminal-view-of"), "the log");
    const command = () => present(host.querySelector<HTMLTextAreaElement>(".run__command"), "the draft");
    const enable = () => present(button("Enable input for Dev"), "Dev input").click();
    act(() => present(host.querySelector<HTMLElement>(".run__cmd"), "Dev").click());
    act(() => present(button("Add command"), "add").click());
    type(command(), "cargo check");
    act(enable);
    const first = log();
    expect(first.dataset.input).toBe("true");
    await act(async () => {
      instance.update({ place: "hidden" });
      instance.update(panel());
    });
    expect(log()).not.toBe(first);
    expect(log().dataset.terminal).toBe("12");
    expect(log().dataset.input).toBe("false");
    expect(command().value).toBe("cargo check");
    expect(document.activeElement).not.toBe(command());
    act(enable);
    act(() => instance.update({ place: "hidden" }));
    expect(host.querySelector(".terminal-view-of")).toBeNull();
    act(() => root.render(null));
    await mount(PRESETS);
    expect(log().dataset.terminal).toBe("12");
    expect(log().dataset.input).toBe("false");
    expect(command().value).toBe("cargo check");
    expect(manager.launchRun).not.toHaveBeenCalled();
    expect(manager.restartRun).not.toHaveBeenCalled();
    expect(manager.stopRun).not.toHaveBeenCalled();
  });

  it("revokes consent across a modal, picking another log and replacement of a terminal", async () => {
    manager.sessions = [running(), running({ id: "s2", terminal: "13", name: "Tests", presetId: "run-2" })];
    await mount(PRESETS);
    const instance = present(view, "the Run view");
    const enable = () => present(button("Enable input for Dev"), "Dev input").click();
    const pick = (index: number) => present(host.querySelectorAll<HTMLElement>(".run__cmd")[index], "a run").click();
    act(() => pick(0));
    act(enable);
    act(() => {
      instance.update({ ...panel(), interactive: false });
      instance.update(panel());
    });
    expect(button("Enable input for Dev")).not.toBeNull();
    act(enable);
    act(() => {
      pick(1);
      pick(0);
    });
    expect(button("Enable input for Dev")).not.toBeNull();
    act(enable);
    manager.sessions = [running({ terminal: "14" })];
    await mount(PRESETS);
    expect(button("Enable input for Dev")).not.toBeNull();
  });

  it("offers no input toggle for a session that is not running", async () => {
    manager.sessions = [running({ status: { kind: "exited", code: 0 } })];
    await mount(PRESETS);
    expect(button("Enable input for Dev")).toBeNull();
    // The log is still there, just read-only.
    expect(document.querySelector(".run__logbox")).not.toBeNull();
    expect(button("Hide the log")).not.toBeNull();
  });

  it("hiding the log disarms input — reopening the same run is read-only again", async () => {
    manager.sessions = [running()];
    await mount(PRESETS);
    act(() => present(button("Enable input for Dev"), "the button with text \"Enable input for Dev\"").click());
    expect(document.querySelector(".run__logbox--interactive")).not.toBeNull();

    act(() => present(button("Hide the log"), "the button with text \"Hide the log\"").click());
    expect(document.querySelector(".run__logbox")).toBeNull();

    act(() => present(document.querySelector<HTMLElement>(".run__cmd"), "the .run__cmd element").click());
    expect(document.querySelector(".run__logbox")).not.toBeNull();
    expect(button("Enable input for Dev")).not.toBeNull();
    expect(document.querySelector(".run__logbox--interactive")).toBeNull();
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
  let host: HTMLElement;
  let root: Root;
  let manager: ReturnType<typeof makeManager>;

  beforeEach(() => {
    vi.clearAllMocks();
    manager = makeManager();
    setRuntime({ manager, ctx });
    kv.get.mockResolvedValue([]);
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    view?.dispose();
    view = undefined;
    setRuntime(null);
  });

  const target = () =>
    present(pickerNamed("Run in"), "the target's picker");

  it("re-highlighting another worktree pane moves the target (the ▶ flow)", async () => {
    const render = async (selectedPaneId: string) => {
      await act(async () => {
        root.render(renderTab(selectedPaneId));
      });
      await act(async () => {});
    };
    await render("pane-1");
    expect(target().textContent).toBe("kd/a");
    await render("pane-2");
    expect(target().textContent).toBe("kd/b");
  });

  it("a manual pick survives re-renders that do NOT change the highlight", async () => {
    const render = async () => {
      await act(async () => {
        root.render(
          renderTab("pane-1"),
        );
      });
      await act(async () => {});
    };
    await render();
    act(() => target().click());
    act(() =>
      present(Array.from(
        document.querySelectorAll<HTMLButtonElement>('[role="option"]'),
      )
        .find((o) => o.textContent === "Workspace folder"), "the matching item")
        .click(),
    );
    expect(target().textContent).toBe("Workspace folder");
    act(() => present(view, "the view").update({ place: "hidden" }));
    await render(); // same highlight → the manual pick holds
    expect(target().textContent).toBe("Workspace folder");
  });

  it("shows the target list above the open log and picks from its portal", async () => {
    manager.sessions = [running()];
    await act(async () => {
      root.render(
        renderTab("pane-2"),
      );
    });
    await act(async () => {});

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
  let host: HTMLElement;
  let root: Root;
  let manager: ReturnType<typeof makeManager>;

  beforeEach(() => {
    vi.clearAllMocks();
    manager = makeManager();
    setRuntime({ manager, ctx });
    kv.get.mockResolvedValue([]);
    // The settings-sourced application list (Settings → Run).
    settingsBag = { openApps: ["Visual Studio Code", "IntelliJ IDEA"] };
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    view?.dispose();
    view = undefined;
    setRuntime(null);
  });

  const mount = async (selectedPaneId = "pane-2") => {
    await act(async () => {
      root.render(renderTab(selectedPaneId));
    });
    // Flush the async reads (presets, the openApp pick, the settings list).
    await act(async () => {});
  };

  const row = () => document.querySelector<HTMLElement>(".run__open");

  it("logs an open the OS refuses, naming the app and the target", async () => {
    openPathWith.mockRejectedValueOnce({ code: 2 });
    await mount();
    await act(async () => present(byText("Open"), "the element with text \"Open\"").click());
    expect(ctx.log.warn).toHaveBeenCalledWith(
      'Open in Visual Studio Code failed for /wt/b: {"code":2}',
    );
  });

  it("opens the CURRENT target in the list's first app when nothing is picked", async () => {
    await mount(); // pane-2 highlighted → target /wt/b
    act(() => present(byText("Open"), "the element with text \"Open\"").click());
    expect(openPathWith).toHaveBeenCalledWith(
      "/wt/b",
      "Visual Studio Code",
    );
  });

  it("a pick is written to the workspace slot and used on open", async () => {
    await mount();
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
    await mount();
    expect(present(present(row(), "the row").querySelector(".dropdown__label"), "the .dropdown__label element").textContent).toBe(
      "IntelliJ IDEA",
    );
  });

  it("a pick that LEFT the settings list falls back to the first app", async () => {
    kv.get.mockImplementation(async (key: unknown) =>
      key === "openApp" ? "Finder" : [],
    );
    await mount();
    expect(present(present(row(), "the row").querySelector(".dropdown__label"), "the .dropdown__label element").textContent).toBe(
      "Visual Studio Code",
    );
  });

  it("an emptied settings list hides the row entirely", async () => {
    settingsBag = { openApps: [] };
    await mount();
    expect(row()).toBeNull();
    expect(byText("Open")).toBeUndefined();
  });
});
