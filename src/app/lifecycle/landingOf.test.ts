import { describe, expect, it } from "vitest";
import { memberDraft } from "../../domain/lifecycle";
import { landingOf } from "./landingOf";

describe("the landing a member's draft carries", () => {
  it("is who asked for it, the person or an agent, as the door wrote it", () => {
    expect(landingOf(memberDraft({ agentType: "claude" }, "impl-1", "user"))).toEqual({ asker: "user" });
    expect(landingOf(memberDraft({ agentType: "claude" }, "impl-1", "agent", "s-1"))).toEqual({ asker: "agent" });
  });

  it("names the member it stands after, as the fork's door wrote it", () => {
    expect(landingOf(memberDraft({ agentType: "claude" }, "impl-2", "user", undefined, "pane-1"))).toEqual({ asker: "user", after: "pane-1" });
  });

  it("names none it stands after for a landing written before it was, or one whose after does not read — who asked still reads", () => {
    // A member's draft as the page wrote it into the machine's journal
    // before a landing named the member it stands after.
    const draft = { agentType: "claude", role: "impl-2" };
    expect(landingOf({ ...draft, landing: { asker: "user" } })).toStrictEqual({ asker: "user" });
    expect(landingOf({ ...draft, landing: { asker: "user", after: 7 } })).toStrictEqual({ asker: "user" });
    expect(landingOf({ ...draft, landing: { asker: "agent", after: null } })).toStrictEqual({ asker: "agent" });
    expect(landingOf({ ...draft, landing: { asker: "agent", after: { pane: "pane-1" } } })).toStrictEqual({ asker: "agent" });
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
