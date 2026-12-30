import { describe, expect, it } from "vitest";
import { memberDraft, paneDraftOf, teamDraftOf, workspaceDraftOf } from "./drafts";

describe("the member a door asks for", () => {
  /** The pane's row of a member's draft, its landing set aside. */
  const row = (draft: ReturnType<typeof memberDraft>) => {
    const { landing: _landing, ...kept } = draft;
    return kept;
  };

  it("is written as a pane is kept: the name trimmed, a blank one none", () => {
    expect(row(memberDraft({ agentType: "claude", name: " api " }, "impl-1", "user"))).toEqual({ agentType: "claude", role: "impl-1", name: "api" });
    expect(row(memberDraft({ agentType: "claude", name: "   " }, "impl-1", "user"))).toEqual({ agentType: "claude", role: "impl-1" });
    expect(row(memberDraft({ agentType: "claude" }, "impl-1", "user"))).toEqual({ agentType: "claude", role: "impl-1" });
  });

  it("carries YOLO only when it is on — an explicit false is none", () => {
    expect(row(memberDraft({ agentType: "claude", yolo: true }, "impl-1", "user"))).toEqual({ agentType: "claude", role: "impl-1", yolo: true });
    expect(row(memberDraft({ agentType: "claude", yolo: false }, "impl-1", "user"))).toEqual({ agentType: "claude", role: "impl-1" });
  });

  it("carries a remote agent's location and the session it resumes as they are", () => {
    const location = { kind: "remote" as const, endpoint: "wss://vps" };
    expect(row(memberDraft({ agentType: "claude", location }, "lead", "user", "s-1"))).toEqual({ agentType: "claude", role: "lead", location, session: { id: "s-1" } });
  });

  it("carries who asked for it as its landing — the person or an agent — beside a row written the same either way", () => {
    const agent = { agentType: "claude", name: " api ", yolo: true };
    const person = memberDraft(agent, "impl-1", "user", "s-1");
    const other = memberDraft(agent, "impl-1", "agent", "s-1");
    expect(person).toEqual({ agentType: "claude", role: "impl-1", name: "api", yolo: true, session: { id: "s-1" }, landing: { asker: "user" } });
    expect(other.landing).toEqual({ asker: "agent" });
    expect(row(other)).toEqual(row(person));
  });

  it("carries the member it stands after in its landing only when one is given", () => {
    const fork = memberDraft({ agentType: "claude" }, "impl-2", "user", undefined, "pane-1");
    expect(fork.landing).toEqual({ asker: "user", after: "pane-1" });
    expect(row(fork)).toEqual({ agentType: "claude", role: "impl-2" });
    expect(memberDraft({ agentType: "claude" }, "impl-2", "user", "s-1").landing).not.toHaveProperty("after");
  });

  it("lands nothing of its landing on the pane: the row read back from the machine has none", () => {
    const location = { kind: "remote" as const, endpoint: "wss://vps" };
    const draft = memberDraft({ agentType: "claude", name: "api", yolo: true, location }, "lead", "user", "s-1");
    const read = paneDraftOf(draft);
    expect(read).toEqual(row(draft));
    expect(read).not.toHaveProperty("landing");
  });
});

describe("a draft read back from the machine", () => {
  it("is the workspace the page drafted, or nothing", () => {
    expect(workspaceDraftOf({ name: "app", cwd: "/repo", worktreeBaseDir: null })).toEqual({ name: "app", cwd: "/repo", worktreeBaseDir: null });
    expect(workspaceDraftOf({ name: "app", cwd: "/repo", worktreeBaseDir: "/wt" })?.worktreeBaseDir).toBe("/wt");
    expect(workspaceDraftOf({ name: "app", cwd: "/repo" })).toBeNull();
    expect(workspaceDraftOf({ name: 1, cwd: "/repo", worktreeBaseDir: null })).toBeNull();
  });

  it("is the team the page drafted, or nothing", () => {
    expect(teamDraftOf({ name: "api" })).toEqual({ name: "api" });
    expect(teamDraftOf(null)).toBeNull();
  });

  it("is the pane the page drafted, every field it carries checked, or nothing", () => {
    const full = { agentType: "claude", role: "lead", name: "A", yolo: true, location: { kind: "remote", endpoint: "http://vps" }, session: { id: "s-1" } };
    expect(paneDraftOf(full)).toEqual(full);
    expect(paneDraftOf({ agentType: "claude", role: "lead" })).toEqual({ agentType: "claude", role: "lead" });
    expect(paneDraftOf({ agentType: "claude" })).toBeNull();
    expect(paneDraftOf({ ...full, yolo: "yes" })).toBeNull();
    expect(paneDraftOf({ ...full, location: { kind: "local" } })).toBeNull();
    expect(paneDraftOf({ ...full, session: {} })).toBeNull();
  });

  it("gives a pane its model only for a conversation it begins here, and is nothing when the model is damaged", () => {
    const modelChoice = { id: "alpha", effort: "high" };
    const location = { kind: "remote" as const, endpoint: "http://vps" };
    const agent = { agentType: "claude", modelChoice };
    expect(paneDraftOf(memberDraft(agent, "lead", "user"))).toEqual({ agentType: "claude", role: "lead", modelChoice });
    expect(memberDraft({ ...agent, location }, "lead", "user")).not.toHaveProperty("modelChoice");
    expect(memberDraft(agent, "lead", "user", "s-1")).not.toHaveProperty("modelChoice");
    const draft = { agentType: "claude", role: "lead" };
    expect(paneDraftOf({ ...draft, location, modelChoice })).toEqual({ ...draft, location });
    for (const damaged of [null, "alpha", {}, { id: "" }, { id: "alpha", effort: "" }, { id: "alpha", effort: 3 }]) {
      expect(paneDraftOf({ ...draft, modelChoice: damaged })).toBeNull();
    }
  });
});
