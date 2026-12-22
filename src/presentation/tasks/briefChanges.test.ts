import { describe, expect, it } from "vitest";
import { briefChanges, briefChangesOnce, type Piece } from "./briefChanges";

/** The two texts a comparison was made of, as far as it shows them. */
const sideOf = (pieces: readonly Piece[], other: Piece["kind"]) => pieces.filter((piece) => piece.kind !== other).map((piece) => piece.text).join("");
const same = (text: string): Piece => ({ kind: "same", text });
const removed = (text: string): Piece => ({ kind: "removed", text });
const added = (text: string): Piece => ({ kind: "added", text });
const counted = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, n) => `w${from + n}`).join(" ");

describe("briefChanges", () => {
  it("tells one changed word as one, in Russian as in English", () => {
    expect(briefChanges("Show the monthly cap here.", "Show the yearly cap here.")).toEqual([same("Show the "), removed("monthly"), added("yearly"), same(" cap here.")]);
    expect(briefChanges("Базу нельзя восстановить молча.", "Базу нельзя восстанавливать молча.")).toEqual([
      same("Базу нельзя "),
      removed("восстановить"),
      added("восстанавливать"),
      same(" молча."),
    ]);
  });

  it("reads a rewritten sentence as one gone and one come, whatever words the two share by chance", () => {
    const [before, after] = ["The currency is always the yuan of China", "A currency may be the dollar or another one"];
    expect(briefChanges(`Start. ${before}`, `Start. ${after}`)).toEqual([same("Start. "), removed(before), added(after)]);
  });

  it("parts two changes by more than three equal words, and joins them by three", () => {
    expect(briefChanges("old a b c old", "new a b c new")).toEqual([removed("old a b c old"), added("new a b c new")]);
    expect(briefChanges("old a b c d old", "new a b c d new").map((piece) => piece.kind)).toEqual(["removed", "added", "same", "removed", "added"]);
  });

  it("ends a change with its line: two rewritten paragraphs are two changes", () => {
    expect(briefChanges("One thing.\n\nThe old end", "Another.\n\nThe new way")).toEqual([
      removed("One thing"),
      added("Another"),
      same(".\n\nThe "),
      removed("old end"),
      added("new way"),
    ]);
  });

  it("leaves out the middle of a long equal part, keeping the words by the changes", () => {
    const pieces = briefChanges(`old ${counted(1, 60)} old ${counted(61, 120)}`, `new ${counted(1, 60)} new ${counted(61, 120)}`);
    expect(pieces.filter((piece) => piece.kind === "same")).toEqual([same(` ${counted(1, 12)} … ${counted(49, 60)} `), same(` ${counted(61, 72)} …`)]);
    // Nothing is left out where the dots would save little.
    expect(briefChanges(`old ${counted(1, 36)} old`, `new ${counted(1, 36)} new`)[2]).toEqual(same(` ${counted(1, 36)} `));
  });

  it("keeps the line breaks and Markdown's signs, and an edit of them alone is an edit", () => {
    expect(briefChanges("- **a**\n- b", "- **a**\n\n- b")).toEqual([same("- **a**\n"), added("\n"), same("- b")]);
  });

  it("tells an empty side by the other alone", () => {
    expect([briefChanges("", "Two pages."), briefChanges("Two pages.", "")]).toEqual([[added("Two pages.")], [removed("Two pages.")]]);
  });

  it("takes two of the longest briefs with nothing in common, compared or past the limit, as one gone and one come", () => {
    const filled = (word: (n: number) => string) => Array.from({ length: 2_000 }, (_, n) => word(n)).join(" ").slice(0, 8_192);
    for (const [was, now] of [
      [filled((n) => `before${n}`), filled((n) => `after${n}`)],
      [Array.from({ length: 8_192 }, (_, n) => ",;"[n % 2]).join(""), Array.from({ length: 8_192 }, (_, n) => "!?"[n % 2]).join("")],
    ]) {
      const pieces = briefChanges(was, now);
      expect(pieces.map((piece) => piece.kind)).toEqual(["removed", "added"]);
      expect([sideOf(pieces, "added"), sideOf(pieces, "removed")]).toEqual([was, now]);
    }
  });

  it("is worked out once for a version", () => {
    const changesOf = briefChangesOnce();
    const first = changesOf({ v: 1, was: "One.", now: "Two." });
    expect(changesOf({ v: 1, was: "One.", now: "Two." })).toBe(first);
    expect(changesOf({ v: 2, was: "Two.", now: "Three." })).not.toBe(first);
  });
});
