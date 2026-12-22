// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { useTasksMenuItem } from "./useTasksMenuItem";

const told = vi.hoisted(() => [] as boolean[]);
vi.mock("../ipc/menu", () => ({
  showTasksInMenu: (shown: boolean) => {
    told.push(shown);
    return Promise.resolve();
  },
}));

it("tells the menu once the settings are in, and again only when the answer changes", () => {
  function Probe({ offered }: { offered: boolean | null }) {
    useTasksMenuItem(offered);
    return null;
  }
  const root = createRoot(document.createElement("div"));
  const render = (offered: boolean | null) => act(() => root.render(createElement(Probe, { offered })));
  render(null);
  expect(told).toEqual([]);
  render(true);
  render(true);
  render(false);
  expect(told).toEqual([true, false]);
  act(() => root.unmount());
});
