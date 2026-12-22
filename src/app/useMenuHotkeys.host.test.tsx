// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { MENU_EVENT, showTasksInMenu } from "../ipc/menu";
import { useHost } from "../testing/host/host";
import { createDragManager, DragManagerProvider } from "../ui/dragManager";
import { useMenuHotkeys, type MenuActions } from "./useMenuHotkeys";

/**
 * The native menu's items on the app itself: an item chosen enters where
 * the app's menu events come in, crosses to the page as the one menu event,
 * and the page does the item's own action.
 */
describe("the native menu, on the host", () => {
  const host = useHost();
  let root: Root | null = null;

  afterEach(() => {
    const at = root;
    root = null;
    if (at) act(() => at.unmount());
  });

  /** Whether the page has asked the app for the menu's event. */
  const listening = () =>
    host().tape.some(({ way, line }) => way === "page →" && line.startsWith('{"cmd":"plugin:event|listen"') && line.includes(`"event":"${MENU_EVENT}"`));

  it("takes the word whether to show Tasks", async () => {
    // The host has no menu bar: what is held is that the app knows the
    // command and reads what the page sends with it.
    await expect(showTasksInMenu(true)).resolves.toBeNull();
    await expect(showTasksInMenu(false)).resolves.toBeNull();
  });

  it("does each item of ours as its own action", async () => {
    const done: (keyof MenuActions)[] = [];
    const record = (name: keyof MenuActions) => () => {
      done.push(name);
    };
    const actions: MenuActions = {
      newWorkspace: record("newWorkspace"),
      newAgent: record("newAgent"),
      closeAgent: record("closeAgent"),
      suspendAgent: record("suspendAgent"),
      toggleMaximize: record("toggleMaximize"),
      minimizeAgent: record("minimizeAgent"),
      openTasks: record("openTasks"),
      openSettings: record("openSettings"),
    };
    function Probe() {
      useMenuHotkeys(actions);
      return null;
    }
    const at = createRoot(document.body.appendChild(document.createElement("div")));
    root = at;
    await act(async () => at.render(createElement(DragManagerProvider, { manager: createDragManager() }, createElement(Probe))));
    await host().until("the page listens to the menu", listening);

    const items: [string, keyof MenuActions][] = [
      ["new-workspace", "newWorkspace"],
      ["new-agent", "newAgent"],
      ["close-agent", "closeAgent"],
      ["suspend-agent", "suspendAgent"],
      ["toggle-maximize", "toggleMaximize"],
      ["minimize-agent", "minimizeAgent"],
      ["tasks", "openTasks"],
      ["settings", "openSettings"],
    ];
    for (const [item] of items) {
      const before = done.length;
      host().menu(item);
      await host().until(`the page did ${item}`, () => done.length > before);
    }
    expect(done).toEqual(items.map(([, action]) => action));
  });
});
