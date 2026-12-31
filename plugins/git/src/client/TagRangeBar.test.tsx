// @vitest-environment happy-dom
import type { GitReference, GitTagFrom, GitTagRange } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { referenceIndex } from "./navigationModel";
import { tagRef } from "./tagComparison";
import { TagRangeBar } from "./TagRangeBar";

let host: HTMLDivElement;
let root: Root;
let restore: () => void;

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-tag-options", 224, 300, 28);
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  restore();
});

const tag = (name: string): GitReference => ({
  name: "refs/tags/" + name, oid: "c".repeat(40), commit: "c".repeat(40), upstream: null, symbolic: null,
});
const end = tag("release/current");
const to = tagRef(end);

function setup(refs: GitReference[]) {
  const { groups } = referenceIndex({
    scope: "scope", version: "version", submodulesUnchecked: false, changes: [], head: { kind: "detached", oid: to.oid },
    repository: { refs: [end, ...refs], graphVersion: "v", upstream: null, ahead: null, behind: null, resolved: [], operation: { kind: "none" } },
  });
  const choose = vi.fn<(value: GitTagFrom) => void>();
  const show = (range?: GitTagRange) => act(async () => root.render(
    <TagRangeBar tags={groups.tags} to={to} from={{ kind: "auto" }} range={range} loading={!range} selected={false}
      onFrom={choose} onBack={vi.fn()} onTip={vi.fn()} onSummary={vi.fn()} />,
  ));
  return { choose, show };
}

const trigger = () => present(host.querySelector<HTMLButtonElement>("button[aria-expanded]"), "starting point");
const options = () => [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')];
const field = () => present(document.querySelector<HTMLInputElement>('[role="combobox"]'), "tag filter");

async function key(value: string) {
  await act(async () => {
    field().dispatchEvent(new KeyboardEvent("keydown", { key: value, bubbles: true, cancelable: true }));
  });
}

it("filters beyond the virtual window and chooses an alias by its full raw identity", async () => {
  const alias = { ...end, name: { bytes: [...new TextEncoder().encode("refs/tags/release/alias-"), 255] } };
  const { choose, show } = setup([...Array.from({ length: 1200 }, (_, i) => tag("v" + i)), alias]);
  await show();
  await act(async () => trigger().click());
  expect(options().length).toBeLessThan(100);
  const input = field();
  const set = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
  await act(async () => {
    set.call(input, "ALIAS");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await show({ to, from: null });
  expect(trigger().textContent).toContain("Beginning");
  expect(field()).toBe(input);
  expect(options()).toHaveLength(1);
  expect(choose).not.toHaveBeenCalled();
  await key("Enter");
  expect(choose).toHaveBeenCalledExactlyOnceWith({ kind: "tag", tag: tagRef(alias) });
  expect(document.activeElement).toBe(trigger());
});

it("keeps an automatic start visible and separates named tags from the two built-in choices", async () => {
  const other = tag("Beginning");
  const { choose, show } = setup([other, { ...tag("tree"), commit: null }]);
  await show({ to, from: null });
  const beginning = trigger().textContent;
  await show({ to, from: tagRef(other) });
  expect(trigger().textContent).toContain("Beginning");
  expect(trigger().textContent).not.toBe(beginning);
  await act(async () => trigger().click());
  expect(options()).toHaveLength(3);
  await key("ArrowDown");
  await key("Escape");
  expect(choose).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(trigger());
  await act(async () => trigger().click());
  await key("ArrowDown");
  await key("Enter");
  expect(choose).toHaveBeenCalledExactlyOnceWith({ kind: "start" });
  await act(async () => trigger().click());
  await act(async () => options()[2].click());
  expect(choose).toHaveBeenLastCalledWith({ kind: "tag", tag: tagRef(other) });
});
