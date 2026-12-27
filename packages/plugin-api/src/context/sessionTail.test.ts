import { describe, expect, it } from "vitest";
import { watchMatches, watchProject } from "../testing.ts";
import type { TailWatch } from "./sessionTail.ts";

const watch: TailWatch = {
  match: [{ key: "type", equals: "user" }, { key: "interruptedMessageId" }],
  keep: ["type", "interruptedMessageId", "at"],
  lane: "status",
};

describe("watchMatches", () => {
  it("joins its clauses with AND, and nothing else", () => {
    // Two rules and no more, on purpose: equality and presence. Everything
    // past that belongs in `read`, where a real language already exists — a
    // descriptor that grows conditions is a query language nobody voted for.
    expect(watchMatches(watch, { type: "user", interruptedMessageId: "m" })).toBe(true);
    expect(watchMatches(watch, { type: "assistant", interruptedMessageId: "m" })).toBe(
      false,
    );
    expect(watchMatches(watch, { type: "user" })).toBe(false);
  });

  it("does not count a blank value as presence", () => {
    // A key written empty is how several stores say "no value". Carried as a
    // hit, it would hand the dialect records that say nothing — and for this
    // dialect, an empty interrupted-message id is exactly a record that says
    // nothing.
    expect(
      watchMatches(watch, { type: "user", interruptedMessageId: "" }),
    ).toBe(false);
    expect(
      watchMatches(watch, { type: "user", interruptedMessageId: null }),
    ).toBe(false);
  });
});

describe("watchProject", () => {
  it("copies the named fields and leaves the store's contents behind", () => {
    // The half that matters for more than cost. A dialect that never names a
    // message field cannot leak a message — not as a rule anyone remembers,
    // but because the field is never copied.
    const record = {
      type: "user",
      interruptedMessageId: "m",
      at: 5,
      message: { content: "everything the model said" },
      cwd: "/home/somebody/secret-project",
    };
    expect(watchProject(watch, record)).toEqual({
      type: "user",
      interruptedMessageId: "m",
      at: 5,
    });
  });

  it("omits a named field the record does not carry", () => {
    expect(watchProject(watch, { type: "user" })).toEqual({ type: "user" });
  });
});
