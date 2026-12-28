import { describe, expect, it } from "vitest";
import { sourceFile } from "@keepdeck/code-kit";
import { diffIndex, diffRows } from "./diffRows";

describe("diff rows", () => {
  const before = sourceFile("old\na\nb\nc\nd\ne\nf\ng\nh\ni\nj\nremove\n");
  const after = sourceFile("new\nadded\na\nb\nc\nd\ne\nf\ng\nh\ni\nj\n");
  const edits = [
    { before: 0, after: 0, removed: 1, added: 2 },
    { before: 11, after: 12, removed: 1, added: 0 },
  ];

  it("pairs replacements once and leaves unmatched cells empty", () => {
    const rows = diffRows(before, after, edits, "split", new Set());
    expect(rows?.length).toBe(13);
    expect(rows?.[0]).toEqual({ kind: "change", before: 0, after: 0 });
    expect(rows?.[1]).toEqual({ kind: "change", after: 1 });
    expect(rows?.[12]).toEqual({ kind: "change", before: 11 });
    expect(diffRows(before, after, edits, "file", new Set())).toHaveLength(12);
    expect(diffRows(before, after, edits, "inline", new Set())).toHaveLength(14);
  });

  it("locates hidden lines on either side and expands exactly the gap", () => {
    const rows = diffRows(before, after, edits, "hunks", new Set()) ?? [];
    expect(rows[6]).toEqual({ kind: "hidden", before: 4, after: 5, count: 4 });
    expect(diffIndex(rows, "before", 7)).toBe(6);
    expect(diffIndex(rows, "after", 5)).toBe(6);
    expect(diffRows(before, after, edits, "hunks", new Set([5]))).toEqual(
      diffRows(before, after, edits, "inline", new Set()),
    );
  });

  it("rejects overlapping or stale ranges and supports a pure deletion with no final LF", () => {
    expect(diffRows(before, after, [edits[0], ...edits], "inline", new Set())).toBeNull();
    expect(diffRows(before, after, edits.slice(0, 1), "split", new Set())).toBeNull();
    expect(diffRows(sourceFile("deleted"), sourceFile(""), [{ before: 0, after: 0, removed: 1, added: 0 }], "split", new Set()))
      .toEqual([{ kind: "change", before: 0 }]);
  });
});
