import type { GitReference } from "@keepdeck/plugin-api";
import { expect, it } from "vitest";
import type { Entry } from "./navigationModel";
import { confirmTagRange, resolveTagRange, tagRef } from "./tagComparison";

function entry(item: GitReference): Entry {
  return { group: "tags", key: JSON.stringify(item.name), title: "tag", current: false, label: "tag", item };
}

it("resolves the exact tag objects even when labels, direct targets and peeled commits coincide", () => {
  const name = (byte: number) => ({ bytes: [...new TextEncoder().encode("refs/tags/"), byte] });
  const to: GitReference = { name: name(255), oid: "a".repeat(64), commit: "c".repeat(64), symbolic: null, upstream: null };
  const from = { ...to, name: name(254) };
  const range = { to: { name: name(255), oid: to.oid }, from: { name: name(254), oid: from.oid } };
  expect(tagRef(to)).toEqual(range.to);
  const tags = [entry(from), entry(to)];
  const result = resolveTagRange(tags, range);
  expect(result?.to).toBe(to);
  expect(result?.from).toBe(from);
  expect(resolveTagRange(tags, { ...range, from: null })).toEqual({ to, from: null });
  const query = { kind: "tagRange", to: tagRef(to), from: { kind: "tag", tag: tagRef(from) } } as const;
  expect(confirmTagRange(tags, query, range)?.choice).toEqual({ kind: "direct", left: from.commit, right: to.commit });
  expect(confirmTagRange(tags, query, { ...range, to: range.from })).toBeUndefined();
  expect(confirmTagRange(tags, query, { ...range, from: range.to })).toBeUndefined();
  expect(confirmTagRange(tags, query, { ...range, from: null })).toBeUndefined();
  expect(confirmTagRange(tags, { ...query, from: { kind: "start" } }, range)).toBeUndefined();
  expect(confirmTagRange(tags, { ...query, from: { kind: "auto" } }, range)).toBeUndefined();
});

it("rejects a removed or retagged endpoint even when the previous commit is still reachable", () => {
  const to: GitReference = { name: "refs/tags/new", oid: "a".repeat(40), commit: "c".repeat(40), symbolic: null, upstream: null };
  const from = { ...to, name: "refs/tags/old" };
  const range = { to: tagRef(to), from: tagRef(from) };
  expect(resolveTagRange([entry(to)], range)).toBeUndefined();
  expect(resolveTagRange([entry(to), entry({ ...from, oid: "d".repeat(40) })], range)).toBeUndefined();
  expect(resolveTagRange([entry({ ...to, commit: null }), entry(from)], range)).toBeUndefined();
});
