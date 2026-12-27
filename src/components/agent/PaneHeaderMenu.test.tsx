// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { PaneWindowView } from "../../presentation/paneHeaderView";
import { PaneHeaderMenu } from "./PaneHeaderMenu";

/** A view as the window's view gives one: Minimize greyed, with why. */
const VIEW: Pick<PaneWindowView, "menu" | "menuLabel"> = {
  menu: [
    { act: "maximize", label: "Maximize", refusal: null },
    { act: "minimize", label: "Minimize", refusal: "Not now." },
    { act: "close", label: "Close", refusal: null },
  ],
  menuLabel: "api actions",
};

describe("PaneHeaderMenu", () => {
  let root: Root;
  const acts = { openTask: vi.fn(), maximize: vi.fn(), minimize: vi.fn(), stop: vi.fn(), restart: vi.fn(), close: vi.fn() };
  const onClose = vi.fn();

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    for (const act of [...Object.values(acts), onClose]) act.mockClear();
    act(() => root.render(createElement(PaneHeaderMenu, { view: VIEW, at: { x: 10, y: 20 }, acts, onClose })));
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const items = () => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")];

  it("draws the view's lines, in its order, under its name", () => {
    expect(present(document.querySelector("[role='menu']"), "the menu").getAttribute("aria-label")).toBe("api actions");
    expect(items().map((item) => item.firstChild?.textContent)).toEqual(["Maximize", "Minimize", "Close"]);
  });

  it("greys a line the view refuses, its refusal drawn under it, and acts on none of it", () => {
    const minimize = items()[1];
    expect(minimize.getAttribute("aria-disabled")).toBe("true");
    expect(present(minimize.querySelector(".kd-menu__refusal"), "the refusal").textContent).toBe("Not now.");
    act(() => minimize.click());
    expect(acts.minimize).not.toHaveBeenCalled();
    expect(items()[0].getAttribute("aria-disabled")).toBeNull();
  });

  it("does the act a line names, and closes", () => {
    act(() => items()[2].click());
    expect(acts.close).toHaveBeenCalledOnce();
    expect(acts.maximize).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledOnce();
  });
});
