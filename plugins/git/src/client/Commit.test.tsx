// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { Commit } from "./Commit";
import type { CommitTip } from "./commitTips";

const row = { oid: "c".repeat(40), parents: [], subject: "Fix search", author: "A", timestamp: 0,
  authorTruncated: false, subjectTruncated: false };
const tips: CommitTip[] = [
  { kind: "head", label: "HEAD" }, { kind: "branch", current: true, label: "main" },
  { kind: "branch", label: "kd/one" }, { kind: "branch", label: "kd/two" },
  { kind: "remote", upstream: true, label: "origin/main" },
  { kind: "tag", label: "release" }, { kind: "tag", label: "stable" },
];
const select = vi.fn();
let host: HTMLDivElement;
let root: Root;
let restore: () => void;

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-commits", 136, 220, 34);
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  select.mockClear();
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
  restore();
});

function show(entries: CommitTip[] = tips, disabled = false) {
  const refs = entries.map(tip => tip.label);
  const rows = [row, { ...row, oid: "d".repeat(40) }];
  act(() => root.render(<FixedList className="kdg-commits" items={{ length: rows.length, at: i => rows[i] }}
    itemKey={item => item.oid} rowHeight={34} ariaLabel="Commit history"
    render={(item, index, tabIndex) => <Commit row={item} tabIndex={tabIndex} selected={false} width={0}
      refs={index ? undefined : refs} tips={index ? undefined : entries} disabled={disabled}
      onMenu={vi.fn()} select={select} />} />));
  return present(host.querySelector<HTMLButtonElement>(".kdg-commit"), "commit");
}

function key(target: Element, key: string) {
  act(() => { target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); });
}

const popup = () => document.querySelector<HTMLElement>(".kdg-tips");

it("shows a tag beside HEAD, counts the current branch once and pins without selecting the commit", () => {
  const button = show();
  const badge = present(button.querySelector<HTMLElement>(".kdg-refs"), "references");
  expect(badge.querySelector("bdi")?.textContent).toBe("main");
  expect(badge.querySelector(".kdg-tip-tag")).not.toBeNull();
  expect(badge.textContent).toContain("+5");
  expect(button.querySelector("button")).toBeNull();
  act(() => { badge.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })); });
  expect(popup()?.querySelectorAll("li")).toHaveLength(6);
  expect(popup()?.textContent).toContain("Remote · upstream");
  for (const tip of tips) expect(popup()?.textContent).toContain(tip.label);
  act(() => badge.click());
  expect(button.dataset.tips).toBe("pinned");
  expect(select).not.toHaveBeenCalled();
  key(button, "Escape");
  expect(popup()).toBeNull();
  act(() => button.click());
  expect(select).toHaveBeenCalledExactlyOnceWith(row);
});

it("keeps arrow navigation in the graph and retires a portal on scroll, update, hold and outside press", () => {
  const button = show();
  act(() => button.focus());
  expect(popup()).not.toBeNull();
  key(button, "ArrowDown");
  expect(document.activeElement).toBe(host.querySelectorAll(".kdg-commit")[1]);
  expect(popup()).toBeNull();
  key(present(document.activeElement, "next row"), "ArrowUp");
  key(button, "ArrowRight");
  expect(button.dataset.tips).toBe("pinned");
  act(() => { host.querySelector(".kdg-commits")?.dispatchEvent(new Event("scroll")); });
  expect(popup()).toBeNull();
  key(button, "ArrowRight");
  show([...tips]);
  expect(popup()).toBeNull();
  key(button, "ArrowRight");
  show(tips, true);
  expect(popup()).toBeNull();
  show(tips);
  key(button, "ArrowRight");
  act(() => { document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); });
  expect(popup()).toBeNull();
  expect(select).not.toHaveBeenCalled();
});

it("wraps a tag-only list above a narrow anchor at the viewport edge and keeps its own scroll", () => {
  const entries = Array.from({ length: 100 }, (_, i) => ({ kind: "tag" as const, label: "release/" + "v".repeat(80) + i }));
  const button = show(entries);
  const badge = present(button.querySelector<HTMLElement>(".kdg-refs"), "tag");
  const unpin = pinListViewport("kdg-tips", 400, 420);
  try {
    vi.spyOn(badge, "getBoundingClientRect").mockReturnValue(new DOMRect(window.innerWidth - 60, window.innerHeight - 30, 56, 20));
    act(() => button.focus());
    const list = present(popup(), "references");
    expect(list.dataset.side).toBe("above");
    expect(parseFloat(list.style.left) + parseFloat(list.style.width)).toBeLessThan(window.innerWidth);
    expect(list.querySelectorAll("li")).toHaveLength(100);
    expect(list.querySelector("li:last-child bdi")?.textContent).toBe(entries[99].label);
    expect(badge.textContent).toContain("+99");
    key(button, "PageDown");
    expect(list.scrollTop).toBeGreaterThan(0);
    act(() => { list.dispatchEvent(new Event("scroll")); });
    expect(popup()).toBe(list);
  } finally {
    unpin();
  }
});
