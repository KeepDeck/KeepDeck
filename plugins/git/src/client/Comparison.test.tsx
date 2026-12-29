// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as codeKit from "@keepdeck/code-kit";
import type { GitComparison, GitContent, GitFileVersion, GitName } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { Comparison } from "./Comparison";

let host: HTMLDivElement;
let root: Root;
let restore: () => void;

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

function show(before: GitFileVersion | null, after: GitFileVersion | null, edits: GitComparison["edits"]) {
  return act(async () => {
    root.render(<Comparison comparison={{ scope: "scope", version: "v", before, after, edits }}
      path="notes" versionLabel="Unstaged" closeRef={null} onClose={() => {}} />);
  });
}

async function choose(mode: string) {
  const options = host.querySelectorAll<HTMLButtonElement>('header [role="radio"]');
  await act(async () => {
    present([...options].find(option => option.textContent === mode), mode).click();
  });
}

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
  expect(host.querySelector('[role="radiogroup"], .kdg-wrap')).toBeNull();
  expect(host.querySelector(".kd-diff")).toBeNull();
});
