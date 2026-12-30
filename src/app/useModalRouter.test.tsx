// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { useModalRouter } from "./useModalRouter";
import { present } from "@keepdeck/plugin-api/testing";

type Router = ReturnType<typeof useModalRouter>;

function Harness({
  transactionOpen,
  out,
}: {
  transactionOpen: boolean;
  out: { current: Router | null };
}) {
  out.current = useModalRouter({ transactionOpen });
  return null;
}

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

function mount() {
  const out = { current: null as Router | null };
  const mounted = createRoot(document.createElement("div"));
  root = mounted;
  const render = (transactionOpen: boolean) =>
    act(() => mounted.render(createElement(Harness, { transactionOpen, out })));
  render(false);
  const router = () => present(out.current, "the modal router");
  return { render, router };
}

describe("useModalRouter", () => {
  it("only replaces a live review with its own workspace's task", () => {
    const { router, render } = mount();
    const focus = { workspaceId: "ws-1", taskId: "task-1" };
    act(() => router().showReview({
      selection: Symbol(),
      workspace: { id: focus.workspaceId, instance: createWorkspaceInstance() },
      number: 7, choices: [{ thread: "thread", location: null }],
      current: () => true, subscribe: () => () => {},
      thread: async () => null, link: async () => false,
    }));
    expect(router().canOpenDialog).toBe(false);
    act(() => router().openTasksFromReview({ ...focus, workspaceId: "ws-2" }));
    expect(router().tasksOpen).toBe(false);
    render(true);
    act(() => router().openTasksFromReview(focus));
    expect(router().tasksOpen).toBe(false);
    render(false);
    act(() => router().openTasksFromReview(focus));
    expect(router().review).toBeNull();
    expect(router().tasksFocus).toEqual(focus);
    expect(router().tasksOpen).toBe(true);
  });

  it("holds one dialog at a time and refuses to open over a transaction", () => {
    const { render, router } = mount();
    let opened = false;
    act(() => {
      opened = router().openSettings("updates");
    });
    expect(opened).toBe(true);
    expect(router().settingsOpen).toBe(true);
    expect(router().settingsSection).toBe("updates");

    act(() => {
      opened = router().openSkills();
    });
    expect(opened).toBe(false); // settings already up
    act(() => router().closeSettings());
    expect(router().settingsOpen).toBe(false);
    expect(router().settingsSection).toBeUndefined();

    render(true); // a confirm/alert is up
    act(() => {
      opened = router().openStats();
    });
    expect(opened).toBe(false);
  });

  it("leaves Escape to the transaction: close verbs no-op while one is up", () => {
    const { render, router } = mount();
    act(() => void router().openStats("achievements"));
    expect(router().statsOpen).toBe(true);

    // An alert pops over the dialog. One Escape press runs BOTH stacked
    // useEscape handlers; the dialog's close must yield to the alert.
    render(true);
    act(() => router().closeStats());
    expect(router().statsOpen).toBe(true);
    expect(router().statsTab).toBe("achievements"); // nothing lost

    render(false); // alert dismissed
    act(() => router().closeStats());
    expect(router().statsOpen).toBe(false);
    expect(router().statsTab).toBe("overview");
  });

  it("retargets an already-open stats dialog instead of swallowing a deep link", () => {
    const { router } = mount();
    act(() => void router().openStats());
    expect(router().statsTab).toBe("overview");
    let result = false;
    act(() => {
      result = router().openStats("limits");
    });
    expect(result).toBe(true);
    expect(router().statsTab).toBe("limits");
  });
});

describe("the MCP servers dialog", () => {
  it("opens and closes under the same gate as every other dialog", () => {
    const { render, router } = mount();
    let opened = false;
    act(() => {
      opened = router().openMcp();
    });
    expect(opened).toBe(true);
    expect(router().mcpOpen).toBe(true);
    expect(router().canOpenDialog).toBe(false);

    // Exclusive with its siblings.
    act(() => {
      opened = router().openSkills();
    });
    expect(opened).toBe(false);

    // A close verb no-ops while a transaction is up, then works.
    render(true);
    act(() => router().closeMcp());
    expect(router().mcpOpen).toBe(true);
    render(false);
    act(() => router().closeMcp());
    expect(router().mcpOpen).toBe(false);
  });
});

describe("the Tasks dialog's focus", () => {
  it("is a task with its workspace: a door names both, one naming a task refocuses an open dialog, and closing forgets it", () => {
    const { router } = mount();
    act(() => void router().openTasks({ workspaceId: "ws-1", taskId: "task-7" }));
    expect(router().tasksFocus).toEqual({ workspaceId: "ws-1", taskId: "task-7" });
    act(() => void router().openTasks({ workspaceId: "ws-2", taskId: "task-7" }));
    expect(router().tasksFocus).toEqual({ workspaceId: "ws-2", taskId: "task-7" });
    // The bar's door names none: what is open stays.
    act(() => void router().openTasks());
    expect(router().tasksFocus).toEqual({ workspaceId: "ws-2", taskId: "task-7" });
    // How its door asks for it is of that opening: one from the list has none.
    act(() => void router().openTasks({ workspaceId: "ws-2", taskId: "task-7", expanded: true }));
    expect(router().tasksFocus).toEqual({ workspaceId: "ws-2", taskId: "task-7", expanded: true });
    act(() => router().focusTask("ws-2", "task-8"));
    expect(router().tasksFocus).toEqual({ workspaceId: "ws-2", taskId: "task-8" });
    act(() => router().closeTasks());
    expect(router().tasksFocus).toBeNull();
  });

  it("opens on a team's board only when no dialog is up, and forgets the team on close", () => {
    const { router } = mount();
    const target = { workspaceId: "ws-1", teamId: "team-2" };
    act(() => void router().openTeamBoard(target));
    expect(router().tasksOpen).toBe(true);
    expect(router().tasksTarget).toEqual(target);
    act(() => expect(router().openTeamBoard({ workspaceId: "ws-1", teamId: "team-1" })).toBe(false));
    expect(router().tasksTarget).toEqual(target);
    act(() => router().closeTasks());
    expect(router().tasksTarget).toBeNull();
  });

  it("keeps the workspace a notification took the person from, the first one, until the dialog closes", () => {
    const { router } = mount();
    act(() => void router().openTasks(null, { from: "ws-1", to: "ws-2" }));
    expect(router().tasksCameFrom).toBe("ws-1");
    act(() => void router().openTasks(null, { from: "ws-2", to: "ws-3" }));
    expect(router().tasksCameFrom).toBe("ws-1");
    act(() => router().closeTasks());
    act(() => void router().openTasks());
    expect(router().tasksCameFrom).toBeNull();
  });

  it("a board putting its task away leaves another workspace's open", () => {
    const { router } = mount();
    act(() => void router().openTasks({ workspaceId: "ws-1", taskId: "task-7" }));
    // An answer still on its way as the workspace is switched comes through
    // what ws-1's board was handed then, not through the latest render's.
    const old = router().focusTask;
    act(() => router().focusTask("ws-2", "task-7"));
    act(() => old("ws-1", null));
    expect(router().tasksFocus).toEqual({ workspaceId: "ws-2", taskId: "task-7" });
    act(() => router().focusTask("ws-2", null));
    expect(router().tasksFocus).toBeNull();
  });
});
