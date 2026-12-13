// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MenuAction } from "../ipc/generated/menu/MenuAction";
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

  beforeEach(() => {
    calls = [];
  });

  afterEach(() => {
    unmount();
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
    openSettings: record("openSettings"),
  };
  function Probe() {
    useMenuHotkeys(actions);
    return null;
  }
  const mount = async () => {
    const at = createRoot(document.body.appendChild(document.createElement("div")));
    root = at;
    await act(async () => at.render(createElement(Probe)));
  };
  const unmount = () => {
    const at = root;
    root = null;
    if (at) act(() => at.unmount());
  };

  it("does for every action of the menu its own", async () => {
    await mount();
    // Every action the menu tells, by the compiler's own count.
    const routes: Record<MenuAction, keyof MenuActions> = {
      newWorkspace: "newWorkspace",
      newAgent: "newAgent",
      closeAgent: "closeAgent",
      suspendAgent: "suspendAgent",
      toggleMaximize: "toggleMaximize",
      openSettings: "openSettings",
    };
    const told = Object.keys(routes).filter((key): key is MenuAction => key in routes);
    for (const action of told) tell(action);
    expect(calls).toEqual(told.map((action) => routes[action]));
  });

  it("listens to the whole menu once, and lets go of it at unmount", async () => {
    await mount();
    expect(listening).toHaveLength(1);
    unmount();
    expect(listening).toHaveLength(0);
  });
});
