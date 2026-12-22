import { describe, expect, it } from "vitest";
import { listStep, typeAhead, type Typed } from "./listCursor";

describe("listStep", () => {
  it("steps and wraps, from none to an end, and ignores other keys", () => {
    expect(listStep("ArrowDown", -1, 3)).toBe(0);
    expect(listStep("ArrowUp", -1, 3)).toBe(2);
    expect(listStep("ArrowDown", 2, 3)).toBe(0);
    expect(listStep("ArrowUp", 0, 3)).toBe(2);
    expect(listStep("Home", 2, 3)).toBe(0);
    expect(listStep("End", 0, 3)).toBe(2);
    expect(listStep("Enter", 0, 3)).toBeNull();
    expect(listStep("ArrowDown", -1, 0)).toBeNull();
  });
});

describe("typeAhead", () => {
  const STATUSES = ["Blocked", "Backlog", "To do", "In progress", "Review", "Done"];
  /** The options the keys lead to, one after another, `apart` ms between. */
  function typing(options: readonly string[], keys: readonly (readonly [key: string, code: string])[], from = 0, apart = 100) {
    let typed: Typed | null = null;
    let at = from;
    return keys.map(([key, code], i) => {
      const found = typeAhead(options, at, typed, { key, code }, 1_000 + i * apart);
      if (found === null) return "no character";
      typed = found.typed;
      if (found.to === null) return null;
      at = found.to;
      return options[at];
    });
  }

  it("finds an option by its first letter, whatever the case, and stays where none starts so", () => {
    expect(typing(STATUSES, [["d", "KeyD"]])).toEqual(["Done"]);
    expect(typing(STATUSES, [["D", "KeyD"]])).toEqual(["Done"]);
    expect(typing(STATUSES, [["x", "KeyX"]])).toEqual([null]);
    expect(typing([], [["x", "KeyX"]])).toEqual([null]);
  });

  it("adds up letters typed together, among options that share a start, and begins anew after a pause", () => {
    const branches = ["kd/a", "kd/bar", "kd/baz", "main"];
    const keys = [["k", "KeyK"], ["d", "KeyD"], ["/", "Slash"], ["b", "KeyB"], ["a", "KeyA"], ["z", "KeyZ"]] as const;
    expect(typing(branches, keys, 3)).toEqual(["kd/a", "kd/a", "kd/a", "kd/bar", "kd/bar", "kd/baz"]);
    expect(typing(branches, [["k", "KeyK"], ["m", "KeyM"]], 3, 600)).toEqual(["kd/a", "main"]);
    expect(typing(branches, [["k", "KeyK"], ["m", "KeyM"]], 3)).toEqual(["kd/a", null]);
  });

  it("steps through the options of one letter as it is typed again, round the end", () => {
    expect(typing(STATUSES, [["b", "KeyB"], ["b", "KeyB"], ["b", "KeyB"]], 5)).toEqual(["Blocked", "Backlog", "Blocked"]);
    expect(typing(STATUSES, [["b", "KeyB"], ["b", "KeyB"]], 5, 600)).toEqual(["Blocked", "Backlog"]);
    // Two of a letter that an option does start with are its start.
    expect(typing(["Android", "Aaron"], [["a", "KeyA"], ["a", "KeyA"]], -1)).toEqual(["Android", "Aaron"]);
  });

  it("reads another layout by its keys, after the letters themselves", () => {
    expect(typing(STATUSES, [["в", "KeyD"]])).toEqual(["Done"]);
    expect(typing(STATUSES, [["и", "Comma"]])).toEqual([null]);
    expect(typing(["Done", "Важное"], [["в", "KeyD"]])).toEqual(["Важное"]);
    // Letters add up on either: "кув" are the keys r, e, d.
    expect(typing(["Ready", "Red"], [["к", "KeyR"], ["у", "KeyE"], ["в", "KeyD"]], -1)).toEqual(["Ready", "Ready", "Red"]);
  });

  it("leaves a key that is no character, and Space, to others", () => {
    expect(typing(STATUSES, [["Shift", "ShiftLeft"], ["F1", "F1"], [" ", "Space"]])).toEqual(["no character", "no character", "no character"]);
  });
});
