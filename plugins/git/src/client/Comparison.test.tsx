// @vitest-environment happy-dom
import { act, createRef, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as codeKit from "@keepdeck/code-kit";
import type { GitComparison, GitContent, GitFileVersion, GitName } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import type { DiffMode, StepChange } from "@keepdeck/ui-kit/DiffView";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { Comparison } from "./Comparison";

let host: HTMLDivElement;
let root: Root;
let restore: () => void;
const stepRef = createRef<StepChange>();

beforeEach(() => {
  installResizeObserver();
  restore = pinListViewport("kdg-comparison-scroll", 300, 270, 20);
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  vi.restoreAllMocks();
  host.remove();
  restore();
});

function file(content: GitContent, path: GitName = "notes", mode = 0o100644): GitFileVersion {
  return { path, mode, oid: null, content };
}

function Viewer({ comparison, path = "notes" }: { comparison?: GitComparison; path?: string }) {
  const [diffMode, setDiffMode] = useState<DiffMode>("hunks");
  const [wrap, setWrap] = useState(true);
  return <Comparison comparison={comparison} diffMode={diffMode} setDiffMode={setDiffMode} wrap={wrap} setWrap={setWrap}
    path={path} versionLabel="Unstaged" closeRef={null} stepRef={stepRef} onClose={() => {}} />;
}

function show(before: GitFileVersion | null, after: GitFileVersion | null, edits: GitComparison["edits"]) {
  return act(async () => {
    root.render(<Viewer comparison={{ scope: "scope", version: "v", before, after, edits }} />);
  });
}

async function choose(mode: string) {
  const options = host.querySelectorAll<HTMLButtonElement>('header [role="radio"]');
  await act(async () => {
    present([...options].find(option => option.textContent === mode), mode).click();
  });
}

function changeButton(direction: "Previous" | "Next") {
  return present(host.querySelector<HTMLButtonElement>(`[aria-label="${direction} change"]`), direction);
}

function step(direction: "Previous" | "Next") {
  act(() => changeButton(direction).click());
}

function currentLines() {
  return [...host.querySelectorAll("[data-current-change] .kd-code__text")].map(node => node.textContent);
}

it("advertises shortcuts only while change navigation is available", async () => {
  const text = file({ kind: "text", text: "new\n" });
  await show(null, text, [{ before: 0, after: 0, removed: 0, added: 1 }]);
  expect(changeButton("Previous").title).toBe("Previous change (⌥↑)");
  expect(changeButton("Previous").getAttribute("aria-keyshortcuts")).toBe("Alt+ArrowUp");
  expect(changeButton("Next").title).toBe("Next change (⌥↓)");
  expect(changeButton("Next").getAttribute("aria-keyshortcuts")).toBe("Alt+ArrowDown");
  await choose("File");
  expect(stepRef.current).toBeNull();
  await choose("Inline");
  expect(stepRef.current).toBeTypeOf("function");
  await show(text, text, []);
  expect(stepRef.current).toBeNull();
  expect(host.querySelector("[aria-keyshortcuts]")).toBeNull();
});

it.each(["Hunks", "Inline", "Split"])("cycles by edit in %s even when several ranges fit on screen", async mode => {
  const left = file({ kind: "text", text: "old\nolder\na\ngone\nb\n" });
  const right = file({ kind: "text", text: "new\na\nb\nadded\n" });
  await show(left, right, [
    { before: 0, after: 0, removed: 2, added: 1 },
    { before: 3, after: 2, removed: 1, added: 0 },
    { before: 5, after: 3, removed: 0, added: 1 },
  ]);
  await choose(mode);
  step("Next");
  expect(currentLines()).toEqual(["gone"]);
  step("Next");
  expect(currentLines()).toEqual(["added"]);
  step("Next");
  expect(currentLines().sort()).toEqual(["new", "old", "older"]);
  step("Previous");
  expect(currentLines()).toEqual(["added"]);
  await choose("File");
  expect(host.querySelector(".kdg-change-steps, [data-current-change]")).toBeNull();
  await show(null, file({ kind: "text", text: "another\n" }), [{ before: 0, after: 0, removed: 0, added: 1 }]);
  await choose("Hunks");
  expect(currentLines()).toEqual([]);
});

it("follows the reading position through folded and expanded context without changing text selection", async () => {
  const gap = "context\n".repeat(90);
  await show(file({ kind: "text", text: "first\n" + gap + "middle\n" + gap + "last\n" }),
    file({ kind: "text", text: gap + gap }), [
      { before: 0, after: 0, removed: 1, added: 0 },
      { before: 91, after: 90, removed: 1, added: 0 },
      { before: 182, after: 180, removed: 1, added: 0 },
    ]);
  const panel = present(host.querySelector<HTMLElement>(".kdg-comparison-scroll"), "scroll panel");
  const scroll = () => act(() => { panel.dispatchEvent(new Event("scroll")); });
  step("Previous");
  scroll();
  expect(currentLines()).toEqual(["last"]);
  expect(host.querySelectorAll(".kd-diff__expand")).toHaveLength(2);
  await choose("Inline");
  scroll();
  expect(currentLines()).toEqual(["last"]);
  panel.scrollTop = 40 * 20;
  scroll();
  step("Next");
  scroll();
  expect(currentLines()).toEqual(["middle"]);
  expect(panel.scrollTop).toBeLessThanOrEqual(91 * 20);
  expect(panel.scrollTop + panel.clientHeight).toBeGreaterThan(91 * 20);
  act(() => {
    panel.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true }));
  });
  step("Previous");
  scroll();
  expect(currentLines()).toEqual(["first"]);
  const clipboardData = new DataTransfer();
  panel.dispatchEvent(new ClipboardEvent("copy", { clipboardData, cancelable: true }));
  expect(clipboardData.getData("text/plain")).toBe(gap + gap);
});

it("keeps the original source available across modes for a deleted file", async () => {
  await show(file({ kind: "text", text: "removed\n" }), null, [{ before: 0, after: 0, removed: 1, added: 0 }]);
  expect(host.querySelector('[data-side="before"]')?.textContent).toBe("removed");
  await choose("Split");
  expect(host.querySelector(".kd-diff__gap")).not.toBeNull();
  act(() => present(host.querySelector<HTMLButtonElement>("[aria-pressed]"), "wrap").click());
  await choose("Inline");
  expect(host.querySelector(".kd-diff--inline")).not.toBeNull();
  expect(host.querySelector(".kd-code--wrap")).toBeNull();
  await choose("File");
  expect(host.querySelector('[data-revision="before"] [data-side="before"]')?.textContent).toBe("removed");
});

it.each([
  ["print(1)", "", "python"],
  ["", "alert(1)", "javascript"],
  ["print(1)", "alert(1)", null],
] as const)("chooses a shared grammar for a .py to .js rename with %j and %j", async (left, right, lang) => {
  const highlight = vi.spyOn(codeKit, "useHighlights").mockReturnValue(null);
  await show(file({ kind: "text", text: left }, "prev.py"), file({ kind: "text", text: right }, "new.js"),
    [{ before: 0, after: 0, removed: left ? 1 : 0, added: right ? 1 : 0 }]);
  expect(highlight).toHaveBeenLastCalledWith([left, right], lang);
});

it("distinguishes an empty addition from a metadata-only change to a byte-named file", async () => {
  const empty = file({ kind: "text", text: "" }, { bytes: [254] });
  await show(null, empty, []);
  expect(host.textContent).toContain("Added");
  expect(host.textContent).toContain("Empty file");
  expect(host.querySelector('[role="radiogroup"], .kdg-wrap')).toBeNull();
  await show(empty, file(empty.content, { bytes: [255] }, 0o100755), []);
  expect(host.textContent).toContain("\\xfe → \\xff");
  expect(host.textContent).toContain("100644 → 100755");
  expect(host.textContent).not.toContain("Added");
  expect(host.querySelector(".kd-diff")).toBeNull();
});

it("reports both sizes when a comparison has no edits available and never invents text changes", async () => {
  await show(file({ kind: "text", text: "é" }), file({ kind: "text", text: "more" }), null);
  expect(host.textContent).toContain("2 bytes");
  expect(host.textContent).toContain("4 bytes");
  expect(host.querySelector(".kd-diff, [role=alert]")).toBeNull();
  await show(file({ kind: "binary", size: 128 }), file({ kind: "tooLarge", size: 2097152 }), null);
  expect(host.textContent).toContain("128 bytes");
  expect(host.textContent).toContain("2097152 bytes");
  expect(host.querySelector('[role="radiogroup"], .kdg-wrap, .kdg-change-steps')).toBeNull();
  expect(host.querySelector(".kd-diff")).toBeNull();
});

it("previews the inspected side of a renamed file without loading images or enabling HTML", async () => {
  const before = file({ kind: "text", text: "# Old\n![badge](https://example.test/x)\n<script>bad()</script>\n" }, "README.MD");
  const after = file({ kind: "text", text: "# New\n" }, "notes.txt");
  await show(before, after, [{ before: 0, after: 0, removed: 3, added: 1 }]);
  const toggle = () => host.querySelector<HTMLButtonElement>('[aria-label="Preview Markdown"]');
  await choose("File");
  expect(toggle()).toBeNull();
  await choose("Split");
  act(() => {
    present(host.querySelector('[data-side="before"]'), "original").dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    window.dispatchEvent(new MouseEvent("mouseup"));
  });
  await choose("File");
  act(() => present(toggle(), "preview").click());
  expect(host.querySelector("h1")?.textContent).toBe("Old");
  expect(host.querySelector("img, script")).toBeNull();
  act(() => present(toggle(), "source").click());
  expect(host.querySelector("h1")).toBeNull();
  expect(host.querySelector('[data-revision="before"]')).not.toBeNull();
});

it("keeps the previewed side and place while the same file is read again", async () => {
  const pair = (old: string, path = "README.md"): GitComparison => ({
    scope: "scope", version: old, edits: [{ before: 0, after: 0, removed: 1, added: 1 }],
    before: file({ kind: "text", text: `# ${old}\n` }, path),
    after: file({ kind: "text", text: "# Current\n" }, path),
  });
  const render = (comparison?: GitComparison, path = "README.md") => act(async () => {
    root.render(<Viewer comparison={comparison} path={path} />);
  });
  const page = () => host.querySelector<HTMLElement>('[aria-label="Markdown preview"]');
  const open = async () => {
    await act(async () => {
      present(host.querySelector('[data-side="before"]'), "original").dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
      window.dispatchEvent(new MouseEvent("mouseup"));
    });
    await choose("File");
    act(() => present(host.querySelector<HTMLButtonElement>('[aria-label="Preview Markdown"]'), "preview").click());
  };
  await render(pair("First"));
  await choose("Split");
  await open();
  const shown = present(page(), "preview");
  shown.scrollTop = 120;
  act(() => { shown.dispatchEvent(new Event("scroll")); });
  await render(undefined);
  expect(page()).toBeNull();
  await render(pair("Second"));
  expect(page()?.querySelector("h1")?.textContent).toBe("Second");
  expect(page()?.scrollTop).toBe(120);
  await render(undefined, "other.md");
  await render(pair("Other", "other.md"), "other.md");
  expect(page()).toBeNull();
});
