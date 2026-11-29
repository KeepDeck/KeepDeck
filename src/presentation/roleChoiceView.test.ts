import { describe, expect, it } from "vitest";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { OpenRole } from "../ipc/generated/roles/OpenRole";
import { NO_ROLE, ROLE_WORDS, roleChoiceReading, roleChoiceView } from "./roleChoiceView";

// Which roles a team is open to is the catalog's answer, from Rust; these
// tests hold what the picker makes of one.
const led: OpenRole[] = [
  { role: "impl", address: "impl-2" },
  { role: "reviewer", address: "reviewer-1" },
];
const view = (open: OpenRole[]) => roleChoiceView(open, shipped.roles);
const values = (open: OpenRole[], picked = NO_ROLE) => view(open).optionsFor(picked).map((option) => option.value);

describe("roleChoiceView", () => {
  it("offers what the team is open to, in the catalog's order, labelled as the catalog names each", () => {
    expect(values(led, "impl")).toEqual(["impl", "reviewer"]);
    expect(view(led).optionsFor("impl")[0].label).toBe("Implementer");
    expect(values(shipped.openToNew, "lead")).toEqual(["lead", "peer"]);
  });

  it("picks nothing in advance: the prompt leads the options until a role is picked", () => {
    expect(view(led).optionsFor(NO_ROLE)[0]).toEqual({ value: NO_ROLE, label: ROLE_WORDS.prompt });
    expect(view(led).addressFor(NO_ROLE)).toBeNull();
    expect(values(led, "impl")).not.toContain(NO_ROLE);
  });

  it("gives the address a pick takes on the team", () => {
    expect(view(led).addressFor("impl")).toBe("impl-2");
    expect(view(led).addressFor("lead")).toBeNull();
  });

  it("asks for a pick by the role's id, never the address it shows", () => {
    // A head of one's own shows the head's address, which asked as an
    // address would seat the built-in lead.
    const head = view([{ role: "chief", address: "lead" }]);
    expect(head.addressFor("chief")).toBe("lead");
    expect(head.askFor("chief")).toBe("chief");
    expect(view(led).askFor("impl")).toBe("impl");
    expect(view(led).askFor("peer")).toBeNull();
    expect(view(led).askFor(NO_ROLE)).toBeNull();
    expect(roleChoiceReading().askFor("impl")).toBeNull();
  });

  it("says so when no role can join, and while the catalog is still asked", () => {
    expect(view(led).unpickedHint).toBe(ROLE_WORDS.unpicked);
    expect(view([]).unpickedHint).toBe(ROLE_WORDS.closed);
    expect(roleChoiceReading().unpickedHint).toBe(ROLE_WORDS.reading);
    expect(roleChoiceReading().optionsFor(NO_ROLE)).toEqual([{ value: NO_ROLE, label: ROLE_WORDS.prompt }]);
  });

  it("keeps a pick while the catalog is still asked, with no address to take yet", () => {
    expect(roleChoiceReading().pickOf("impl")).toBe("impl");
    expect(roleChoiceReading().addressFor("impl")).toBeNull();
  });

  it("keeps a pick only while the team is open to it", () => {
    expect(view(led).pickOf("impl")).toBe("impl");
    expect(view(led).pickOf("peer")).toBe(NO_ROLE);
    expect(view(led).pickOf(NO_ROLE)).toBe(NO_ROLE);
  });
});
