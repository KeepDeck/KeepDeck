import { describe, expect, it } from "vitest";
import { addressExamples } from "../ipc/generated/roles/addressExamples";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Preview } from "../ipc/generated/roles/Preview";
import type { Role } from "../ipc/generated/roles/Role";
import { addressForm, offersSeveral, pickPlace, placeOf, placeOptions, placeValue, previewWords, STANDING_WORDS, withSeveral } from "./rolePlaceView";

const role = (id: string): Role => {
  const found = shipped.roles.find((candidate) => candidate.id === id);
  if (!found) throw new Error(`no ${id} in the shipped catalog`);
  return found;
};

describe("addressForm", () => {
  it("spells a pseudonym's addresses as Rust numbers its holders, pseudonym by pseudonym", () => {
    // The page's one spelling of them, held to the examples Rust writes.
    expect(addressExamples.length).toBeGreaterThan(0);
    for (const example of addressExamples) {
      const form = addressForm({ name: example.pseudonym, repeatable: example.repeatable });
      expect(form).toBe(example.second === null ? example.first : `${example.first}, ${example.second}, …`);
    }
  });
});

describe("placeOptions", () => {
  const options = placeOptions(shipped);

  it("offers the head's place first, then a pseudonym of its own, then every other built-in's, each carrying its place", () => {
    expect(options.map((option) => option.place)).toEqual([
      { kind: "implements", pseudonym: "lead" },
      { kind: "declares", standing: "reports", repeatable: true },
      { kind: "declares", standing: "peer", repeatable: true },
      ...shipped.implementable.filter((pseudonym) => pseudonym.standing !== "leads").map((pseudonym) => ({ kind: "implements", pseudonym: pseudonym.name })),
    ]);
    for (const option of options) expect(option.value).toBe(placeValue(option.place));
    expect(new Set(options.map((option) => option.value)).size).toBe(options.length);
  });

  it("says each place as the catalog labels its built-in, at the addresses it gives", () => {
    expect(options[0].label).toBe("Heads the team — at lead, one per team");
    expect(options[1].label).toBe(`At an address of its own — ${STANDING_WORDS.reports}`);
    const reviewer = options.find((option) => option.value === "implements:reviewer");
    expect(reviewer?.label).toBe(`As a ${role("reviewer").label} — at reviewer-1, reviewer-2, …, ${STANDING_WORDS.reports}`);
    // Only what the catalog lists is offered to implement.
    const fewer = placeOptions({ ...shipped, implementable: shipped.implementable.filter((pseudonym) => pseudonym.name !== "tester") });
    expect(fewer.some((option) => option.value === "implements:tester")).toBe(false);
  });
});

describe("a role's place", () => {
  it("is read off its wire fields: a built-in's pseudonym not its id, or its own as it stands", () => {
    const docs: Role = { ...role("impl"), id: "docs", pseudonym: "docs", origin: "own", stored: true, repeatable: false };
    expect(placeOf(docs)).toEqual({ kind: "declares", standing: "reports", repeatable: false });
    expect(placeOf({ ...docs, id: "deep-reviewer", pseudonym: "reviewer" })).toEqual({ kind: "implements", pseudonym: "reviewer" });
    expect(placeOf({ ...role("lead"), id: "chief", origin: "own" })).toEqual({ kind: "implements", pseudonym: "lead" });
    // The built-in head's id is its pseudonym, and no role declares a head.
    expect(placeOf(role("lead"))).toEqual({ kind: "implements", pseudonym: "lead" });
  });

  it("asks for several only of a pseudonym of its own, and keeps the box as ticked when another of its own is picked", () => {
    const own = { kind: "declares", standing: "reports", repeatable: false } as const;
    const reviewer = { kind: "implements", pseudonym: "reviewer" } as const;
    expect(offersSeveral(own)).toBe(true);
    expect(offersSeveral(reviewer)).toBe(false);
    expect(withSeveral(own, true)).toEqual({ ...own, repeatable: true });
    expect(withSeveral(reviewer, true)).toEqual(reviewer);
    const options = placeOptions(shipped);
    expect(pickPlace(options, "declares:peer", own)).toEqual({ kind: "declares", standing: "peer", repeatable: false });
    expect(pickPlace(options, "implements:reviewer", own)).toEqual(reviewer);
    expect(pickPlace(options, "gone", own)).toEqual(own);
  });
});

describe("previewWords", () => {
  it("says where teammates would write while a label makes a role, and nothing while it does not", () => {
    const named: Preview = { kind: "named", id: "deep-reviewer", pseudonym: { name: "reviewer", standing: "reports", repeatable: true } };
    expect(previewWords(named)).toBe("Teammates will write to it at reviewer-1, reviewer-2, …");
    expect(previewWords({ kind: "named", id: "chief", pseudonym: { name: "lead", standing: "leads", repeatable: false } })).toBe("Teammates will write to it at lead");
    // Typing is free: why a label makes no role is said on save.
    expect(previewWords({ kind: "refused", refusal: { kind: "badLabel" } })).toBeNull();
    expect(previewWords({ kind: "refused", refusal: { kind: "taken" } })).toBeNull();
    expect(previewWords({ kind: "notRunning" })).toBeNull();
    expect(previewWords(null)).toBeNull();
  });
});
