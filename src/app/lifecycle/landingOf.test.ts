import { describe, expect, it } from "vitest";
import { memberDraft } from "../../domain/lifecycle";
import { landingOf } from "./landingOf";

describe("the landing a member's draft carries", () => {
  it("is who asked for it, the person or an agent, as the door wrote it", () => {
    expect(landingOf(memberDraft({ agentType: "claude" }, "impl-1", "user"))).toEqual({ asker: "user" });
    expect(landingOf(memberDraft({ agentType: "claude" }, "impl-1", "agent", "s-1"))).toEqual({ asker: "agent" });
  });

  it("is none for a draft written before landings were — it lands quietly, as an agent's does", () => {
    // A member's draft as the page wrote it into the machine's journal
    // before it carried a landing: a retry after a crash still reads it.
    expect(landingOf({ agentType: "claude", role: "impl-1", name: "api" })).toBeNull();
  });

  it("is none for a landing that does not read, never a guess at who asked", () => {
    const draft = { agentType: "claude", role: "impl-1" };
    expect(landingOf({ ...draft, landing: "user" })).toBeNull();
    expect(landingOf({ ...draft, landing: null })).toBeNull();
    expect(landingOf({ ...draft, landing: { asker: "robot" } })).toBeNull();
    expect(landingOf({ ...draft, landing: {} })).toBeNull();
    expect(landingOf(null)).toBeNull();
  });
});
