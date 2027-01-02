// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PaneHeaderView } from "../../presentation/paneHeaderView";
import { paneStartView } from "../../presentation/sessionStartView";
import {
  AgentPaneHeader,
  type AgentPaneHeaderProps,
} from "./AgentPaneHeader";
import { present } from "@keepdeck/plugin-api/testing";


const baseProps: AgentPaneHeaderProps = {
  paneId: "pane-1",
  title: "Claude 1",
  start: paneStartView({}, "/repo"),
  keyboardFocusEnabled: true,
  focused: false,
  solo: false,
  view: { status: { tone: "started", label: "Idle", tooltip: "Idle" }, stateWord: null, role: null, ctx: null },
  mark: "plain",
  task: null,
  onOpenTask: () => {},
  onGiveBack: () => {},
  minimize: null,
  keep: false,
  onRename: () => {},
  onMinimize: () => {},
  onKeep: () => {},
  onToggleFocus: () => {},
  onClose: () => {},
  onSelect: () => {},
  onGrab: () => {},
};

/** The minimize rule's refusal of the last on the grid. */
const LAST = { kind: "lastVisible" } as const;

const view = (over: Partial<PaneHeaderView> = {}): PaneHeaderView => ({
  ...baseProps.view,
  ...over,
});

/**
 * The header direct — every badge value arrives settled, exactly the
 * component's contract. The tracker→pane integration stays in
 * AgentPane.test; THIS file is where a new badge's rendering gets pinned
 * without constructing a whole pane.
 */
describe("AgentPaneHeader", () => {
  let host: HTMLElement;
  let root: Root;

  const render = (over: Partial<AgentPaneHeaderProps> = {}) =>
    act(() =>
      root.render(createElement(AgentPaneHeader, { ...baseProps, ...over })),
    );

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  it("leads with the status dot, its words in the tooltip, and maps the tone to a class", () => {
    render({ view: view({ status: { tone: "working", label: "Working", tooltip: "Working · now" } }) });
    const dot = present(host.querySelector<HTMLElement>(".pane__status"), "the .pane__status element");
    expect(dot.className).toBe("pane__status pane__status--working");
    expect(dot.textContent).toBe("");
    expect(dot.title).toBe("Working · now");
    // First in the identity: how the agent is doing reads before who it is.
    expect(present(host.querySelector(".pane__identity"), "the .pane__identity element").firstElementChild).toBe(dot);
  });

  it("says the state in words only when the view hands it a word", () => {
    const status = { tone: "waiting" as const, label: "Needs approval", tooltip: "" };
    render({ view: view({ status, stateWord: "Needs approval" }) });
    const word = present(host.querySelector<HTMLElement>(".pane__state"), "the .pane__state element");
    expect(word.textContent).toBe("Needs approval");
    expect(word.className).toBe("pane__state pane__state--waiting");

    render({ view: view({ status }) });
    expect(host.querySelector(".pane__state")).toBeNull();
  });

  it("shows context as a number with its level class, only when the view has it", () => {
    render({ view: view({ ctx: { label: "82%", title: "Context 82% used", level: "warn" } }) });
    const ctx = present(host.querySelector<HTMLElement>(".pane__ctx"), "the .pane__ctx element");
    expect(ctx.textContent).toBe("82%");
    expect(ctx.className).toBe("pane__ctx pane__ctx--warn");
    expect(ctx.title).toBe("Context 82% used");

    render();
    expect(host.querySelector(".pane__ctx")).toBeNull();
  });

  it("names the role after the title, and reads context as plain text left of YOLO", () => {
    render({
      yolo: true,
      view: view({
        role: { text: "lead", title: "" },
        ctx: { label: "49%", title: "Context 49% used", level: "ok" },
      }),
    });
    // The role is identity: after the title, led by a silent separator it
    // carries inside itself (so the ladder never counts a separate item).
    const identity = [...present(host.querySelector(".pane__identity"), "the .pane__identity element").children].map(
      (el) => el.className.split(" ")[0],
    );
    expect(identity.slice(-3)).toEqual(["pane__title", "pane__role", "pane__start"]);
    const sep = present(host.querySelector(".pane__role > .pane__sep"), "the .pane__role > .pane__sep element");
    expect(sep.getAttribute("aria-hidden")).toBe("true");
    // Context is the session's reading, not its name: in the cluster, just
    // before the bolt.
    const actions = [...present(host.querySelector(".pane__actions"), "the .pane__actions element").children].map(
      (el) => el.className.split(" ")[0],
    );
    expect(actions.indexOf("pane__ctx")).toBe(actions.indexOf("yolo-mark") - 1);
  });

  it("carries no branch: the branch is the team's, said once above the deck", () => {
    render({ view: view({ role: { text: "impl-1", title: "" } }) });
    expect(host.querySelector(".pane__branch")).toBeNull();
  });

  it("renames inline: double-click edits, Enter commits, Escape abandons", () => {
    const onRename = vi.fn();
    render({ onRename });
    const title = present(host.querySelector<HTMLElement>(".pane__title"), "the .pane__title element");
    act(() =>
      title.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })),
    );
    const input = present(host.querySelector<HTMLInputElement>(".pane__rename"), "the .pane__rename element");
    expect(input.value).toBe("Claude 1");
    // The shared field's look, not a pane-private copy of it.
    expect(input.classList.contains("rename-input")).toBe(true);

    act(() => {
      // Through the native setter: React's value tracker dedupes a plain
      // `.value =` write and would swallow the input event.
      present(present(Object.getOwnPropertyDescriptor(
        window.HTMLInputElement.prototype,
        "value",
      ), "the value setter").set, "the value setter").call(input, "Renamed");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
      );
    });
    expect(onRename).toHaveBeenCalledWith("Renamed");
    expect(host.querySelector(".pane__rename")).toBeNull();
  });

  it("sheds window controls by role: minimize needs the rule's leave, maximize needs company", () => {
    // The last on the grid → no minimize button; solo → no maximize either.
    render({ solo: true, minimize: LAST });
    expect(host.querySelector(".pane__action--minimize")).toBeNull();
    expect(host.querySelectorAll(".pane__action")).toHaveLength(0);

    const onMinimize = vi.fn();
    render({ solo: false, onMinimize });
    act(() => present(host.querySelector<HTMLButtonElement>(".pane__action--minimize"), "the minimize control").click());
    expect(onMinimize).toHaveBeenCalledOnce();
    // A maximized pane hides minimize (restore is the way back).
    render({ solo: false, focused: true, onMinimize });
    expect(host.querySelector(".pane__action--minimize")).toBeNull();
  });

  it("offers Keep on the stage in words on a pane on loan to the maximize, before Restore — and on no other", () => {
    const onKeep = vi.fn();
    render({ focused: true, keep: true, onKeep });
    const keep = present(host.querySelector<HTMLButtonElement>(".pane__action--keep"), "the keep control");
    expect(keep.textContent).toBe("Keep on the stage");
    expect(keep.title).toBe("Keep Claude 1 on the stage once the maximize ends");
    expect(keep.nextElementSibling?.getAttribute("aria-label")).toBe("Restore Claude 1");
    act(() => keep.click());
    expect(onKeep).toHaveBeenCalledOnce();

    render({ focused: true, keep: false });
    expect(host.querySelector(".pane__action--keep")).toBeNull();
  });

  it("names the one task its agent is on after the role, all of it in the tip, and a press opens it — a Control-click does not, nor grabs the tile", () => {
    const task = { id: "task-7", ring: { fill: 50, tone: "working" as const, label: "In progress", decorative: true }, progress: null, more: null, box: null, tip: ["task-7 · In progress · Fix it"], label: "Open task-7" };
    const acts = { onOpenTask: vi.fn(), onSelect: vi.fn(), onGrab: vi.fn() };
    render({ task, view: view({ role: { text: "impl-1", title: "" } }), ...acts });
    const chip = present(host.querySelector<HTMLButtonElement>(".pane__task-open"), "the task's chip");
    expect(host.querySelector(".pane__role + .pane__task-place")?.contains(chip)).toBe(true);
    expect([chip.textContent, chip.title, chip.getAttribute("aria-label")]).toEqual(["task-7", task.tip.join("\n"), task.label]);
    act(() => void chip.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true })));
    expect(acts.onOpenTask).not.toHaveBeenCalled();
    act(() => {
      chip.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true }));
      chip.click();
    });
    expect(acts.onOpenTask).toHaveBeenCalledExactlyOnceWith("task-7");
    expect(acts.onGrab).not.toHaveBeenCalled();
    expect(acts.onSelect).not.toHaveBeenCalled();

    // Of one with subtasks, how far they have come: after it, and to a reader in its name alone.
    render({ task: { ...task, progress: { count: "2/5", parts: [{ tone: "done", share: 40 }], label: "2 of 5 tasks done", summary: "2 of 5 done", composition: null } }, ...acts });
    const done = present(host.querySelector<HTMLButtonElement>(".pane__task + .pane__task-done > button"), "how far the subtasks have come");
    expect([done.textContent, done.title, done.querySelector(".status-bar") !== null]).toEqual(["2/5", task.tip.join("\n"), true]);
    // A press there opens the task too, and is no stop of the keys' nor a second word to a reader.
    acts.onOpenTask.mockClear();
    act(() => {
      done.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true }));
      present(done.querySelector<HTMLElement>(".status-bar"), "the bar").click();
    });
    expect(acts.onOpenTask).toHaveBeenCalledExactlyOnceWith("task-7");
    expect([acts.onGrab, acts.onSelect].map((act) => act.mock.calls.length)).toEqual([0, 0]);
    expect([done.tabIndex, done.closest("[aria-hidden='true']") !== null]).toEqual([-1, true]);

    render();
    expect(host.querySelector(".pane__task, .pane__task-done")).toBeNull();
  });

  describe("with several tasks", () => {
    const row = (id: string, title: string) => ({ id, title, ring: { fill: 50, tone: "working" as const, label: "In progress" }, holder: null, progress: null });
    const several = (...rows: ReturnType<typeof row>[]) => ({
      id: rows[0].id,
      ring: { fill: 50, tone: "working" as const, label: "In progress", decorative: true },
      progress: { count: "2/5", parts: [], label: "2 of 5 tasks done", summary: "2 of 5 done", composition: null },
      more: rows.length === 1 ? null : { text: `+${rows.length - 1}`, label: `${rows.length - 1} more under way` },
      box: rows.length === 1 ? null : { head: `${rows.length} tasks under way`, rows },
      tip: rows.map(({ id }) => id),
      label: `Open ${rows[0].id}`,
    });
    const [seven, eight, nine] = [row("task-7", "Fix it"), row("task-8", "Write it"), row("task-9", "Say it")];
    const box = () => document.querySelector<HTMLElement>(".tasks__box");
    const lines = () => [...(box()?.querySelectorAll("button") ?? [])];
    const count = () => present(host.querySelector<HTMLButtonElement>(".pane__task-more"), "the count");
    const rests = (on: Element) => {
      vi.useFakeTimers();
      act(() => void on.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
      act(() => void vi.advanceTimersByTime(500));
      vi.useRealTimers();
    };

    it("lists them all in a box where the pointer rests on the task, on the count or on the bar, no browser's tip beside it, and a press of one opens it", () => {
      const acts = { onOpenTask: vi.fn(), onSelect: vi.fn(), onGrab: vi.fn() };
      render({ task: several(seven, eight, nine), ...acts });
      expect(host.querySelectorAll(".pane__task-place [title]")).toHaveLength(0);
      expect([count().textContent, count().getAttribute("aria-label")]).toEqual(["+2", "2 more under way"]);
      for (const part of [".pane__task-open", ".pane__task-more", ".pane__task-bar"]) {
        rests(present(host.querySelector(part), part));
        expect(lines().map((line) => line.textContent), part).toEqual(["task-7Fix it", "task-8Write it", "task-9Say it"]);
        act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "k" })));
        expect(box()).toBeNull();
        act(() => void present(host.querySelector(part), part).dispatchEvent(new MouseEvent("mouseout", { bubbles: true })));
      }
      rests(count());
      // Between its lines it is no part of the bar that drags the tile.
      act(() => void present(box(), "the box").firstElementChild?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true })));
      act(() => lines()[2].click());
      expect(acts.onOpenTask).toHaveBeenCalledExactlyOnceWith("task-9");
      expect([box(), acts.onGrab.mock.calls.length, acts.onSelect.mock.calls.length]).toEqual([null, 0, 0]);
    });

    it("opens the task named by a press on its key, and the box by one on the count, the keys in it only if a key opened it", () => {
      const acts = { onOpenTask: vi.fn(), onSelect: vi.fn() };
      render({ task: several(seven, eight), ...acts });
      act(() => present(host.querySelector<HTMLButtonElement>(".pane__task-open"), "the key").click());
      expect(acts.onOpenTask).toHaveBeenCalledExactlyOnceWith("task-7");
      act(() => void count().dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })));
      expect([lines().length, box()?.contains(document.activeElement)]).toEqual([2, false]);
      act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "k" })));
      act(() => count().click());
      expect(document.activeElement).toBe(lines()[0]);
      act(() => void document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })));
      expect([box(), document.activeElement]).toEqual([null, count()]);
      expect([acts.onOpenTask.mock.calls.length, acts.onSelect.mock.calls.length]).toEqual([1, 0]);
    });

    it("loses a line with its task, the keyboard staying in the box, and goes with the last but one", async () => {
      render({ task: several(seven, eight, nine) });
      act(() => count().click());
      render({ task: several(eight, nine) });
      await act(() => new Promise((done) => setTimeout(done, 0)));
      expect([lines().map((line) => line.textContent), box()?.contains(document.activeElement)]).toEqual([["task-8Write it", "task-9Say it"], true]);
      render({ task: several(nine) });
      expect([box(), host.querySelector(".pane__task-more")]).toEqual([null, null]);
      expect(document.activeElement).toBe(host.querySelector(".pane__task-open"));
    });
  });

  describe("its menu", () => {
    /** Right-click the bar where `target` is; whether the page's own menu
     * was kept off. */
    const rightClick = (target: Element = present(host.querySelector(".pane__bar"), "the bar")) => {
      const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 12 });
      act(() => target.dispatchEvent(event));
      return event.defaultPrevented;
    };
    const items = () => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")];
    const menu = () => document.querySelector("[role='menu']");

    afterEach(() => {
      // Its list is portaled to the page: leave none to the next case.
      act(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    });

    it("opens on a right click on the bar, with its three acts, named for the pane", () => {
      render();
      expect(menu()).toBeNull();
      expect(rightClick()).toBe(true);
      expect(present(menu(), "the menu").getAttribute("aria-label")).toBe("Claude 1 actions");
      expect(items().map((item) => item.textContent)).toEqual(["Maximize", "Minimize", "Close"]);
    });

    it("keeps Restart addressed to the run the menu opened for", () => {
      const first = vi.fn();
      const next = vi.fn();
      render({ onRestartRunning: first });
      rightClick();
      render({ onRestartRunning: next });
      const restart = items().find((item) => item.textContent === "Restart agent");
      act(() => present(restart ?? null, "Restart agent").click());
      expect(first).toHaveBeenCalledOnce();
      expect(next).not.toHaveBeenCalled();
    });

    it("withdraws Restart from an open menu when it becomes unavailable", () => {
      render({ onRestartRunning: vi.fn() });
      rightClick();
      render();
      expect(items().map((item) => item.textContent)).not.toContain("Restart agent");
    });

    it("offers Stop separately from Close when the machine allows it", () => {
      const onStop = vi.fn();
      const onClose = vi.fn();
      render({ onStop, onClose });
      rightClick();
      const stop = items().find((item) => item.textContent === "Stop agent");
      act(() => present(stop ?? null, "Stop agent").click());
      expect(onStop).toHaveBeenCalledOnce();
      expect(onClose).not.toHaveBeenCalled();
    });

    it("opens the task its agent is on, as its chip does", () => {
      const onOpenTask = vi.fn();
      render({ onOpenTask, task: { id: "task-7", ring: { fill: 50, tone: "working", label: "In progress", decorative: true }, progress: null, more: null, box: null, tip: [], label: "" } });
      rightClick();
      expect(items()[0].textContent).toBe("Open task-7");
      act(() => items()[0].click());
      expect(onOpenTask).toHaveBeenCalledExactlyOnceWith("task-7");
    });

    it("is the one act of a Control-click on a control — the control's own act not done as well", () => {
      const acts = { onToggleFocus: vi.fn(), onMinimize: vi.fn(), onClose: vi.fn() };
      render({ solo: false, ...acts });
      for (const control of host.querySelectorAll<HTMLButtonElement>(".pane__actions button")) {
        expect(rightClick(control)).toBe(true);
        act(() => void control.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true })));
      }
      expect(items()).toHaveLength(3);
      expect(acts.onToggleFocus).not.toHaveBeenCalled();
      expect(acts.onMinimize).not.toHaveBeenCalled();
      expect(acts.onClose).not.toHaveBeenCalled();
      act(() => present(host.querySelector<HTMLButtonElement>(".pane__action--minimize"), "minimize").click());
      expect(acts.onMinimize).toHaveBeenCalledOnce();
    });

    it("opens from anywhere on the bar — its controls too — whatever controls a narrow bar keeps", () => {
      render();
      expect(rightClick(present(host.querySelector(".pane__title"), "the title"))).toBe(true);
      expect(items()).toHaveLength(3);
    });

    it("greys a line the pane cannot do, saying why under it, and does nothing on it", () => {
      const onMinimize = vi.fn();
      const onToggleFocus = vi.fn();
      render({ solo: true, minimize: LAST, onMinimize, onToggleFocus });
      rightClick();
      const [maximize, minimize, close] = items();
      expect(maximize.getAttribute("aria-disabled")).toBe("true");
      expect(maximize.textContent).toBe("MaximizeAlready fills the stage");
      expect(minimize.getAttribute("aria-disabled")).toBe("true");
      expect(present(minimize.querySelector(".kd-menu__refusal"), "minimize's refusal").textContent).toBe(
        "Can't minimize the last agent on the stage.",
      );
      expect(close.getAttribute("aria-disabled")).toBeNull();
      act(() => minimize.click());
      act(() => maximize.click());
      expect(onMinimize).not.toHaveBeenCalled();
      expect(onToggleFocus).not.toHaveBeenCalled();
    });

    it("does each line's act through the pane's own callback, and closes", () => {
      const acts = { onToggleFocus: vi.fn(), onMinimize: vi.fn(), onClose: vi.fn() };
      render({ ...acts });
      const pick = (at: number) => {
        rightClick();
        act(() => items()[at].click());
        expect(menu()).toBeNull();
      };
      pick(0);
      expect(acts.onToggleFocus).toHaveBeenCalledOnce();
      pick(1);
      expect(acts.onMinimize).toHaveBeenCalledOnce();
      pick(2);
      expect(acts.onClose).toHaveBeenCalledOnce();
    });

    it("offers a maximized pane Restore and Minimize", () => {
      render({ focused: true });
      rightClick();
      expect(items().map((item) => [item.textContent, item.getAttribute("aria-disabled")])).toEqual([
        ["Restore", null],
        ["Minimize", null],
        ["Close", null],
      ]);
    });

    it("stays shut while the title is being renamed", () => {
      render();
      act(() =>
        present(host.querySelector(".pane__title"), "the title").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })),
      );
      expect(host.querySelector(".pane__rename")).not.toBeNull();
      rightClick();
      expect(menu()).toBeNull();
    });
  });

  it("says where the keys go by its title's class alone — none while plain", () => {
    const title = () => present(host.querySelector(".pane__title"), "the title").className;
    render();
    expect(title()).toBe("pane__title");
    for (const mark of ["dim", "here", "away"] as const) {
      render({ mark });
      expect(title()).toBe(`pane__title pane__title--${mark}`);
      // Only the title: the bar wears nothing of it.
      expect(present(host.querySelector(".pane__bar"), "the bar").className).toBe("pane__bar");
    }
  });

  it("wears its role as a reading, not a door", () => {
    // The role is the address teammates use, so the header says it. It
    // opens nothing: a role is picked when the member is added, and the
    // pane's team is the one the stage has open.
    render({ view: view({ role: { text: "impl-1", title: "impl-1 on team api" } }) });
    const role = present(host.querySelector<HTMLElement>(".pane__role"), "the .pane__role element");
    expect(present(role.querySelector(".pane__role-text"), "the .pane__role-text element").textContent).toBe("impl-1");
    expect(role.title).toBe("impl-1 on team api");
    expect(role.closest("button")).toBeNull();
  });

  it("shows no badge for a pane on no team", () => {
    render();
    expect(host.querySelector(".pane__role")).toBeNull();
  });
});
