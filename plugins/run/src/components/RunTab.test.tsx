// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { RunPreset, RunSession } from "../domain";
import { setRuntime } from "../runtime";
import { inertViewPorts, openerOf } from "../runPorts.test-support";
import { RunTab } from "./RunTab";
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
        createElement(RunTab, { workspace, selectedPaneId }),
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
    setRuntime(null);
  });

  it("every command gets a row; the idle glyph launches in the current target", async () => {
    await mount(PRESETS);
    const names = [...document.querySelectorAll(".run__cmd-name")].map(
      (n) => n.textContent,
    );
    expect(names).toEqual(["Dev", "Tests"]);

    await act(async () => present(button("Run: Dev"), "Run Dev").click());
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
    await act(async () => present(button("Run again: Dev (kd/a)"), "Run Dev again in kd/a").click());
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
    await act(async () => present(button("Run again: Dev"), "Run Dev again").click());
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
      running({ command: "pnpm dev --old", worktree: "/wt/a", branch: "kd/a" }),
      running({ id: "s2", name: "Tests", presetId: "run-2" }),
    ];
    await mount(PRESETS);
    act(() => present(host.querySelector<HTMLElement>(".run__cmd--child"), "the other worktree").click());
    await act(async () => present(button("Restart Dev"), "Restart Dev").click());
    expect(manager.restartRun).toHaveBeenCalledWith("s1", PRESETS[0]);
    expect(manager.launchRun).not.toHaveBeenCalled();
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
    setRuntime(null);
  });

  const target = () =>
    present(pickerNamed("Run in"), "the target's picker");

  it("re-highlighting another worktree pane moves the target (the ▶ flow)", async () => {
    const render = async (selectedPaneId: string) => {
      await act(async () => {
        root.render(createElement(RunTab, { workspace, selectedPaneId }));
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
          createElement(RunTab, { workspace, selectedPaneId: "pane-1" }),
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
    await render(); // same highlight → the manual pick holds
    expect(target().textContent).toBe("Workspace folder");
  });

  it("shows the target list above the open log and picks from its portal", async () => {
    manager.sessions = [running()];
    await act(async () => {
      root.render(
        createElement(RunTab, { workspace, selectedPaneId: "pane-2" }),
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
    setRuntime(null);
  });

  const mount = async (selectedPaneId = "pane-2") => {
    await act(async () => {
      root.render(createElement(RunTab, { workspace, selectedPaneId }));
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
