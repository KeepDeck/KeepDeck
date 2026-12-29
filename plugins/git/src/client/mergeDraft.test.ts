import { expect, it } from "vitest";
import { choose, editResult, startMerge } from "./mergeDraft";

const file = { scope: "scope", version: "v", token: "token", index: 0 };
const last = "<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> branch\n";
const middle = "<<<<<<<<< HEAD\r\n1\r\n2\r\n||||||||| base\r\n0\r\n=========\r\n3\r\n4\r\n>>>>>>>>> branch\r\n";

it("matches remaining conflicts by content, keeps hand edits and restores exact endings", () => {
  const draft = startMerge({ ...file, working: "fixed\r\n" + middle + last, blocks: [
    { kind: "conflict", base: "old\n", ours: "gone", theirs: "gone too" },
    { kind: "conflict", base: "0\r\n", ours: "1\r\n2\r\n", theirs: "3\r\n4\r\n" },
    { kind: "conflict", base: "old last", ours: "mine", theirs: "yours" },
  ] });
  expect(draft.regions).toHaveLength(2);
  expect(choose(draft, "base").text).toBe("fixed\r\n0\r\n" + last);
  const mixed = choose(choose(choose(draft, "ours"), "ours", 0), "theirs", 1);
  expect(mixed.text).toBe("fixed\r\n2\r\n4\r\n" + last);
  const hand = editResult(mixed, "fixed\nupdated\n4\n" + last);
  expect(choose(choose(hand, "ours"), "ours").text).toBe(hand.text);
  expect(choose({ ...hand, current: 1 }, "theirs").text).toBe("fixed\r\nupdated\r\n4\r\nyours");
  expect(choose(choose(mixed, "base"), "base")).toEqual(draft);
});

it("ignores examples, matches joined changes and accepts the shared edges of zdiff3", () => {
  const a = { kind: "conflict", ours: "1\n", base: "a\n", theirs: "2\n" } as const;
  const b = { ...a, ours: "3\n", base: "b\n", theirs: "4\n" };
  const working = last + "<<<<<<< HEAD\n1\nsame\n3\n=======\n2\nsame\n4\n>>>>>>> branch\n";
  const draft = startMerge({ ...file, working, blocks: [{ kind: "common", text: last }, a, { kind: "common", text: "same\n" }, b] });
  expect(draft.regions).toHaveLength(1);
  expect(choose(draft, "base").text).toBe(last + "a\nsame\nb\n");
  const compact = startMerge({ ...file, working: "prefix\n" + last, blocks: [
    { ...a, ours: "prefix\nmine", theirs: "prefix\nyours" },
  ] });
  expect(choose(compact, "ours").text).toBe("prefix\nmine");
});

it("keeps a saved result verbatim when there are no working markers", () => {
  const draft = startMerge({ ...file, working: "resolved", blocks: [
    { kind: "conflict", base: "old", ours: "ours", theirs: "theirs" },
  ] });
  expect(draft.regions).toEqual([]);
  expect(draft.text).toBe("resolved");
});
