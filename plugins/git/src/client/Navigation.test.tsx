// @vitest-environment happy-dom
import type { GitReference, GitSnapshot, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Navigation } from "./Navigation";
import { referenceIndex } from "./navigationModel";

const workspace: WorkspaceSnapshot = {
  id: "ws", instance: "one", name: "Project", cwd: "/root",
  teams: [{ id: "one", name: "First", cwd: "/team", branch: "topic" }, { id: "two", name: "Pending" }],
  panes: [{ id: "other", name: "Other", agentType: "test", cwd: "/unassigned" }],
};
const ref = (name: GitReference["name"]): GitReference => ({
  name, oid: "c".repeat(40), commit: "c".repeat(40), symbolic: null, upstream: null,
});
const snapshot = (refs: GitReference[]): GitSnapshot => ({
  submodulesUnchecked: false,
  scope: "scope", version: "status", changes: [], head: { kind: "branch", branch: "topic", oid: "c".repeat(40) },
  repository: { graphVersion: "v", refs, resolved: [], operation: { kind: "none" }, upstream: null, ahead: null, behind: null },
});

let host: HTMLDivElement;
let root: Root;
let restore: () => void;

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-nav-list", 312, 240, 26);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  restore();
});

function show(state?: GitSnapshot, teamId?: string) {
  const handlers = { onFold: vi.fn(), onTarget: vi.fn(), onReference: vi.fn(), onMenu: vi.fn() };
  const { groups } = referenceIndex(state);
  act(() => root.render(<Navigation {...handlers} workspace={workspace} teamId={teamId} referenceGroups={groups} />));
  return handlers;
}

function item(name: string) {
  return present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-item")]
    .find(button => button.getAttribute("aria-label") === name), name);
}

function key(target: Element, value: string, shiftKey = false) {
  act(() => { target.dispatchEvent(new KeyboardEvent("keydown", { key: value, shiftKey, bubbles: true, cancelable: true })); });
}

function filter(text: string) {
  const input = present(host.querySelector("input"), "navigation filter");
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  act(() => {
    set.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return input;
}

it("allows switching only between assigned directories even without a repository snapshot", () => {
  const { onTarget, onMenu } = show();
  expect([...host.querySelectorAll(".kdg-nav-item")].map(el => el.getAttribute("aria-label"))).toEqual(["Project", "First"]);
  act(() => item("First").click());
  expect(item("First").getAttribute("aria-pressed")).toBe("true");
  expect(item("Project").getAttribute("aria-current")).toBe("true");
  expect(onTarget).not.toHaveBeenCalled();
  key(item("First"), "F10", true);
  expect(onMenu).toHaveBeenCalledWith({ x: 12, y: 312 }, { teamId: "one" });
  key(item("First"), "Enter");
  expect(onTarget).toHaveBeenCalledWith("one");
  const next = show(undefined, "one");
  act(() => { item("Project").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(next.onTarget).toHaveBeenCalledWith(undefined);
});

it.each(["click", "contextmenu"])("moves Enter from the filter to the second result on %s", event => {
  const second = ref("refs/heads/fix-two");
  const { onReference, onMenu } = show(snapshot([ref("refs/heads/fix-one"), second]));
  const input = filter("fix-");
  const button = item("fix-two");
  let menuTarget: Element | null = null;
  onMenu.mockImplementation(() => { menuTarget = document.activeElement; });
  act(() => {
    input.focus();
    button.dispatchEvent(new MouseEvent(event, { bubbles: true, cancelable: true }));
  });
  if (event === "contextmenu") expect(menuTarget).toBe(button);
  expect(onReference).not.toHaveBeenCalled();
  key(present(document.activeElement, "keyboard target"), "Enter");
  expect(onReference).toHaveBeenCalledExactlyOnceWith(second);
});

it("groups nested tags at the commit and keeps tags without a local commit available to copy", () => {
  const inner = { ...ref("refs/tags/inner"), oid: "a".repeat(40) };
  const outer = { ...ref("refs/tags/outer"), oid: "b".repeat(40) };
  const tree = { ...ref("refs/tags/tree"), oid: "d".repeat(40), commit: null };
  const state = snapshot([inner, outer, tree]);
  const { labels } = referenceIndex(state);
  expect([...labels]).toEqual([["c".repeat(40), ["HEAD", "tag inner", "tag outer"]]]);
  const { onReference, onMenu } = show(state);
  key(item("outer"), "Enter");
  expect(onReference).toHaveBeenCalledExactlyOnceWith(outer);
  const target = item("tree");
  expect(target.textContent).toContain("No local commit");
  key(target, "Enter");
  expect(onReference).toHaveBeenCalledTimes(1);
  key(target, "ContextMenu");
  expect(onMenu).toHaveBeenCalledWith(expect.anything(), tree);
});

it("indexes each raw name once for both the graph badges and the sidebar", () => {
  const names = ["refs/heads/topic", "refs/remotes/origin/topic", "refs/tags/release"];
  const read = vi.fn((name: string) => name);
  const state = snapshot(names.map(name => ({ ...ref(name), get name() { return read(name); } })));
  present(state.repository, "repository").upstream = "origin/topic";
  const { labels, groups } = referenceIndex(state);
  expect(labels.get("c".repeat(40))).toEqual(["HEAD", "topic", "↑ origin/topic", "tag release"]);
  expect(groups.branches[0].current).toBe(true);
  expect(read).toHaveBeenCalledTimes(names.length);
});

it("uses the original raw Git reference for selection, menus and activation across groups", () => {
  const raw = ref({ bytes: [...new TextEncoder().encode("refs/heads/topic-"), 255] });
  const remote = ref("refs/remotes/origin/topic");
  const tag = ref("refs/tags/release");
  const { onReference, onMenu } = show(snapshot([raw, ref("refs/heads/topic"), remote, tag, ref("refs/stash")]));
  expect(host.textContent).not.toContain("stash");
  expect(item("topic").getAttribute("aria-current")).toBe("true");
  const button = item("topic-\\xff");
  act(() => button.click());
  expect(onReference).not.toHaveBeenCalled();
  const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 45, clientY: 72 });
  act(() => { button.dispatchEvent(event); });
  expect(event.defaultPrevented).toBe(true);
  expect(onMenu).toHaveBeenCalledWith({ x: 45, y: 72 }, raw);
  key(button, "Enter");
  expect(onReference.mock.calls[0][0]).toBe(raw);
  key(item("origin/topic"), "Enter");
  expect(onReference.mock.calls[1][0]).toBe(remote);
  act(() => { item("release").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  expect(onReference.mock.calls[2][0]).toBe(tag);
});

it("animates only manual folds and reverses a fast keyboard and mouse toggle in place", () => {
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame", "performance"] });
  try {
    const box = () => host.querySelector<HTMLElement>(".kdg-nav-rows > [style*='overflow: clip']");
    const height = () => Number.parseFloat(present(box(), "moving group").style.height);
    const refs = [ref("refs/heads/topic"), ref("refs/heads/next"),
      ...Array.from({ length: 60 }, (_, i) => ref("refs/remotes/origin/other-" + i))];
    show(snapshot([ref("refs/heads/removed"), ...refs]));
    show(snapshot(refs));
    expect(box()).toBeNull();
    const list = present(host.querySelector(".kdg-nav-list"), "navigation list");
    act(() => {
      list.scrollTop = 52;
      list.dispatchEvent(new Event("scroll"));
    });
    const group = present([...host.querySelectorAll<HTMLButtonElement>(".kdg-nav-group")]
      .find(button => button.textContent?.includes("Branches")), "branches");
    group.focus();
    key(group, "ArrowLeft");
    const start = height();
    act(() => { vi.advanceTimersByTime(48); });
    const midway = height();
    expect(midway).toBeGreaterThan(0);
    expect(midway).toBeLessThan(start);
    act(() => group.click());
    expect(height()).toBeCloseTo(midway);
    act(() => { vi.advanceTimersByTime(300); });
    expect(box()).toBeNull();
    expect(document.activeElement).toBe(group);
    expect(list.scrollTop).toBe(52);
    expect(item("topic").closest("[inert]")).toBeNull();
    filter("next");
    expect(box()).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

it("collapses without motion when reduced motion is requested", () => {
  const media = window.matchMedia("(prefers-reduced-motion: reduce)");
  Object.defineProperty(media, "matches", { value: true });
  const preference = vi.spyOn(window, "matchMedia").mockReturnValue(media);
  try {
    show();
    const group = present(host.querySelector<HTMLButtonElement>(".kdg-nav-group"), "directories");
    act(() => group.click());
    expect(group.getAttribute("aria-expanded")).toBe("false");
    expect(host.querySelector(".kdg-nav-item")).toBeNull();
  } finally {
    preference.mockRestore();
  }
});

it("moves focus beyond the rendered window and finds refs inside a folded group", () => {
  const refs = Array.from({ length: 2000 }, (_, i) => ref("refs/heads/feature-" + i));
  const { onReference } = show(snapshot(refs));
  // happy-dom does not dispatch scroll after the list moves scrollTop.
  const list = present(host.querySelector(".kdg-nav-list"), "navigation list");
  expect(host.querySelectorAll(".kdg-nav-item").length).toBeLessThan(100);
  key(item("Project"), "End");
  act(() => { list.dispatchEvent(new Event("scroll")); });
  expect(document.activeElement).toBe(item("feature-1999"));
  key(item("feature-1999"), "Enter");
  expect(onReference).toHaveBeenCalledWith(refs[1999]);
  key(item("feature-1999"), "ArrowLeft");
  act(() => { list.dispatchEvent(new Event("scroll")); });
  const group = present(document.activeElement, "branch group");
  key(group, "ArrowLeft");
  expect(group.getAttribute("aria-expanded")).toBe("false");
  expect(host.querySelectorAll(".kdg-nav-item").length).toBeLessThan(100);
  const input = filter("FEATURE-1976");
  key(input, "ArrowDown");
  expect(document.activeElement).toBe(item("feature-1976"));
  key(item("feature-1976"), "Enter");
  expect(onReference).toHaveBeenLastCalledWith(refs[1976]);
  key(item("feature-1976"), "Escape");
  expect(input.value).toBe("");
  expect(document.activeElement).toBe(input);
});
