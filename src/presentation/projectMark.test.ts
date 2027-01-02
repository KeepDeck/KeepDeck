import { describe, expect, it, vi } from "vitest";
import type { Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { projectInitials, projectMarks } from "./projectMark";

const project = (id: string, name: string, mark?: string): Project => ({
  id,
  instance: createProjectInstance(),
  name,
  folders: [{ id: "root", path: `/${id}` }],
  worktreeBaseDir: null,
  panes: [],
  ...(mark !== undefined && { mark }),
});
const marksOf = (deck: Project[]) => {
  const marks = projectMarks(deck);
  return deck.map((w) => marks.get(w.id));
};

describe("projectInitials", () => {
  it("takes two words' initials, else a word's first two letters, case as typed", () => {
    expect(projectInitials("KeepDeck")).toBe("KD");
    expect(projectInitials("keepdeck.ai")).toBe("ka");
    expect(projectInitials("web app")).toBe("wa");
    expect(projectInitials("mnemo")).toBe("mn");
    expect(projectInitials("24/7 bot")).toBe("27");
    expect(projectInitials("")).toBe("?");
  });

  it("takes whole characters of any script, and skips a word with no letter in it", () => {
    expect(projectInitials("Разработка")).toBe("Ра");
    expect(projectInitials("Тест проект")).toBe("Тп");
    expect(projectInitials("项目")).toBe("项目");
    // Not half of the rocket: the emoji is no word here.
    expect(projectInitials("🚀 ship")).toBe("sh");
  });
});

describe("projectMarks — unique across the deck", () => {
  it("walks the KeepDeck three apart: KD, KW, Kp — the first one keeps the plain initials", () => {
    expect(marksOf([project("a", "KeepDeck"), project("b", "KeepDeck Web"), project("c", "KeepDeck promo")])).toEqual(["KD", "KW", "Kp"]);
  });

  it("gives two of one name the next rung, and the digit when the ladder runs out", () => {
    expect(marksOf([project("a", "Test"), project("b", "Test")])).toEqual(["Te", "Tt"]);
    expect(marksOf([project("a", "x"), project("b", "x"), project("c", "x")])).toEqual(["x", "x2", "x3"]);
  });

  it("tries each numbered mark once even when the entire deck shares one prefix", () => {
    const deck = Array.from({ length: 128 }, (_, i) => project(`id-${i}`, "x"));
    const probes = vi.spyOn(Set.prototype, "has");
    const count = () => probes.mock.calls.filter(([key]) => typeof key === "string" && /^x\d*$/.test(key)).length;
    try {
      const assigned = projectMarks(deck);
      const cold = count();
      const again = projectMarks(deck);
      const changedPanes = projectMarks(deck.map((entry) => ({ ...entry, panes: [] })));
      const total = count();
      expect(assigned.get("id-127")).toBe("x128");
      expect(cold).toBeGreaterThan(0);
      expect(cold).toBeLessThanOrEqual(2 * deck.length);
      expect(total).toBe(cold);
      expect(again).toBe(assigned);
      expect(changedPanes).toBe(assigned);
    } finally {
      probes.mockRestore();
    }
  });

  it("keeps reservations in deck order across edits, restores and reads of older versions", () => {
    const a = project("a", "𐐀");
    const b = project("b", "𐐀");
    const reserved = project("c", "custom", "𐐀2");
    const archived: Project = { ...a, archived: { phase: "archived", at: "2026-12-01T00:00:00Z" } };
    const original = [archived, b, reserved];
    expect(marksOf(original)).toEqual(["𐐀", "𐐀3", "𐐀2"]);
    expect(marksOf([a, b, reserved])).toEqual(["𐐀", "𐐀3", "𐐀2"]);
    expect(projectMarks([b, a, reserved]).get("b")).toBe("𐐀");
    expect(marksOf([b, a, { ...reserved, mark: "𐐀4" }])).toEqual(["𐐀", "𐐀2", "𐐀4"]);
    expect(marksOf([b, { ...a, name: "Beta" }, { ...reserved, mark: "𐐀4" }])).toEqual(["𐐀", "Be", "𐐀4"]);
    expect(marksOf(original)).toEqual(["𐐀", "𐐀3", "𐐀2"]);
  });

  it("lets deck order decide who keeps the plain initials", () => {
    expect(marksOf([project("b", "KeepDeck Web"), project("a", "KeepDeck")])).toEqual(["KD", "Ke"]);
  });

  it("never changes the person's own letters, and takes them out of everyone else's reach", () => {
    // A chosen KD on Languages claims it: KeepDeck walks past it.
    expect(marksOf([project("a", "KeepDeck"), project("b", "Languages", "KD"), project("c", "KeepDeck Web")])).toEqual(["Ke", "KD", "KW"]);
  });

  it("leaves a deck with nothing in common as it was", () => {
    expect(marksOf([project("a", "Mnemo"), project("b", "Roblox"), project("c", "isp team")])).toEqual(["Mn", "Ro", "it"]);
  });
});
