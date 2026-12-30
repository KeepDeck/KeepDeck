// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MenuAction } from "../ipc/generated/menu/MenuAction";
import { log } from "../ipc/log";
import { createDragManager, DragManagerProvider, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { useMenuHotkeys, type MenuActions } from "./useMenuHotkeys";

/** The handlers listening to the menu now, as the page subscribed them. */
const listening: ((action: MenuAction) => void)[] = [];
vi.mock("../ipc/menu", async (original) => ({
  ...(await original<typeof import("../ipc/menu")>()),
  onMenuAction: (handler: (action: MenuAction) => void) => {
    listening.push(handler);
    return Promise.resolve(() => {
      listening.splice(listening.indexOf(handler), 1);
    });
  },
}));

/** The menu telling the page `action`, to every handler listening. */
const tell = (action: MenuAction) => {
  for (const handler of [...listening]) handler(action);
};

describe("useMenuHotkeys", () => {
  let root: Root | null = null;
  let calls: string[];
  let drags: DragManager;

  beforeEach(() => {
    calls = [];
    drags = createDragManager();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    unmount();
    // The press let go: the rest a cancelled gesture keeps is spent, and no
    // test inherits it.
    window.dispatchEvent(pointerEvent("pointerup"));
    document.body.innerHTML = "";
  });

  const record = (name: keyof MenuActions) => () => {
    calls.push(name);
  };
  const actions: MenuActions = {
    newWorkspace: record("newWorkspace"),
    newAgent: record("newAgent"),
    closeAgent: record("closeAgent"),
    suspendAgent: record("suspendAgent"),
    toggleMaximize: record("toggleMaximize"),
    minimizeAgent: record("minimizeAgent"),
    openTasks: record("openTasks"),
    toggleTools: record("toggleTools"),
    toggleToolsPin: record("toggleToolsPin"),
    openSettings: record("openSettings"),
  };
  function Probe({ ready }: { ready: boolean }) {
    useMenuHotkeys(ready ? actions : null);
    return null;
  }
  const mount = async (ready = true) => {
    const at = createRoot(document.body.appendChild(document.createElement("div")));
    root = at;
    const render = (enabled: boolean) => act(async () =>
      at.render(createElement(DragManagerProvider, { manager: drags }, createElement(Probe, { ready: enabled }))),
    );
    await render(ready);
    return render;
  };
  const unmount = () => {
    const at = root;
    root = null;
    if (at) act(() => at.unmount());
  };

  it("drops workspace and maximize commands until the host confirms the page", async () => {
    const render = await mount(false);
    tell("newWorkspace");
    tell("toggleMaximize");
    expect(calls).toEqual([]);
    await render(true);
    expect(calls).toEqual([]);
    tell("newWorkspace");
    tell("toggleMaximize");
    expect(calls).toEqual(["newWorkspace", "toggleMaximize"]);
    await render(false);
    tell("newWorkspace");
    tell("toggleMaximize");
    expect(calls).toEqual(["newWorkspace", "toggleMaximize"]);
  });

  it("does for every action of the menu its own", async () => {
    await mount();
    // Every action the menu tells, by the compiler's own count.
    const routes: Record<MenuAction, keyof MenuActions> = {
      newWorkspace: "newWorkspace",
      newAgent: "newAgent",
      closeAgent: "closeAgent",
      suspendAgent: "suspendAgent",
      toggleMaximize: "toggleMaximize",
      minimizeAgent: "minimizeAgent",
      openTasks: "openTasks",
      toggleTools: "toggleTools",
      toggleToolsPin: "toggleToolsPin",
      openSettings: "openSettings",
    };
    const told = Object.keys(routes).filter((key): key is MenuAction => key in routes);
    for (const action of told) tell(action);
    expect(calls).toEqual(told.map((action) => routes[action]));
  });

  it("passes over an action it does not know, saying so in the log, and does the next it knows", async () => {
    const warned = vi.spyOn(log, "warn").mockImplementation(() => {});
    await mount();
    // Not one of the page's actions: what the type says cannot come, told
    // as the wire would carry it.
    expect(() => {
      for (const handler of [...listening]) Reflect.apply(handler, undefined, ["notAnAction"]);
    }).not.toThrow();
    expect(calls).toEqual([]);
    expect(warned).toHaveBeenCalledWith("web:menu", expect.stringContaining('"notAnAction"'));
    tell("newAgent");
    expect(calls).toEqual(["newAgent"]);
  });

  it("listens to the whole menu once, and lets go of it at unmount", async () => {
    await mount();
    expect(listening).toHaveLength(1);
    unmount();
    expect(listening).toHaveLength(0);
  });

  /** A press on the page that is a gesture at once; its end, said in `calls`. */
  const startGesture = () =>
    drags.start(pointerEvent("pointerdown"), {
      source: "label",
      startThresholdPx: 0,
      onCancel: (_frame, reason) => calls.push(`cancel:${reason}`),
    });

  it("ends the gesture under way first, as the menu's, and does the item after", async () => {
    await mount();
    startGesture();
    tell("toggleMaximize");
    expect(calls).toEqual(["cancel:menu", "toggleMaximize"]);
    expect(drags.current()).toBeNull();
  });

  it("with no gesture under way, only does the item", async () => {
    await mount();
    tell("toggleMaximize");
    expect(calls).toEqual(["toggleMaximize"]);
  });
});
