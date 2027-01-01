import { describe, expect, it } from "vitest";
import { TEAM_FULL_MESSAGE } from "../domain/deck";
import type { NoAnswer, OwnerRefusal, Refusal, Standing } from "../domain/lifecycle";
import { intentOutcomeText, noAnswerText, ownerRefusalText, provisioningFailureText, refusalText, restartOutcomeText, standingNotice, startFailureText, wakeFailedText } from "./lifecycleWords";
import { sessionHeldText } from "./resumeWords";

const refusals: Refusal[] = [
  { kind: "alreadyClosing" },
  { kind: "busy" },
  { kind: "notFound" },
  { kind: "barrierUp" },
  { kind: "journalUnavailable" },
  { kind: "journalStuck" },
  { kind: "locationHeld" },
  { kind: "targetLeaving" },
  { kind: "archived" },
  { kind: "worktreeNotCreated", path: "/wt/review", reason: "no space" },
  { kind: "teamNotMoved", path: "/wt/review" },
  { kind: "alreadyUp" },
  { kind: "cannotStop" },
  { kind: "cannotSuspend" },
  { kind: "agentUnavailable" },
  { kind: "provisioning" },
  { kind: "sessionsDown" },
  { kind: "forkStepExpired" },
  { kind: "planExpired" },
  { kind: "forkUnfinished" },
  { kind: "changed" },
  { kind: "rejected", why: { kind: "role", why: "taken", role: "lead" } },
];
const silences: NoAnswer[] = [{ kind: "unavailable" }, { kind: "unknown" }];

describe("the lifecycle's words", () => {
  it("explains worktree base failures and preserves earlier provisioning messages", () => {
    expect(provisioningFailureText("git_base_replaced")).toContain("replacement refs");
    expect(provisioningFailureText("git_base_unavailable")).toContain("available locally");
    expect(provisioningFailureText("Directory already exists")).toBe("Directory already exists");
  });

  it("say a failed wake's plan by the why its build gave, and by their own words when it gave a blank one", () => {
    expect(wakeFailedText("plan", "the transcript store moved")).toBe("the transcript store moved");
    expect(wakeFailedText("plan", "resume-command-refused")).toContain("cannot run its resume command");
    const own = wakeFailedText("plan", null);
    expect(own.trim()).not.toBe("");
    expect(wakeFailedText("plan", "")).toBe(own);
    expect(wakeFailedText("plan", " \n ")).toBe(own);
  });

  it("say a start refused for its model in one sentence, and any other failure as it came", () => {
    const sentence = "This agent did not accept the chosen model. Try again or start a new agent with another model.";
    for (const code of ["model-choice-not-carried", "model-command-refused"]) {
      expect(startFailureText(code)).toBe(sentence);
      expect(wakeFailedText("plan", code)).toBe(sentence);
    }
    expect(startFailureText("not started: NoScreen")).toBe("not started: NoScreen");
  });

  it("explains refusals in the context of the requested restart", () => {
    const refused = (refusal: Refusal) => ({ kind: "refused" as const, refusal });
    expect(restartOutcomeText(refused({ kind: "changed" }), "resume")).toContain("agent or conversation changed");
    expect(restartOutcomeText(refused({ kind: "provisioning" }), "fresh")).toContain("team folder");
    expect(restartOutcomeText(refused({ kind: "agentUnavailable" }), "resume")).toContain("cannot resume");
    expect(restartOutcomeText(refused({ kind: "agentUnavailable" }), "fresh")).toContain("new session");
    expect(restartOutcomeText(refused({ kind: "busy" }), "resume")).toBe(refusalText({ kind: "busy" }));
  });

  it("say each refusal kind in its own sentence, borrowed from no other", () => {
    const said = refusals.map(refusalText);
    expect(said.every((text) => text.trim().length > 0)).toBe(true);
    expect(new Set(said).size).toBe(said.length);
  });

  it("say an owner's refusal by its kind, and one this build does not know without guessing", () => {
    const owners: OwnerRefusal[] = [
      { kind: "gone", what: "workspace" },
      { kind: "gone", what: "team" },
      { kind: "gone", what: "agent" },
      { kind: "unreadable", what: "agent" },
      { kind: "notTaken", what: "team" },
      { kind: "notTaken", what: "move" },
      { kind: "teamFull" },
      { kind: "role", why: "taken", role: "lead" },
      { kind: "sessionHeld" },
      { kind: "noBranch" },
      { kind: "wrongOwner", command: "addTeam" },
      { kind: "notAsked" },
      { kind: "failed" },
      { kind: "unknown" },
    ];
    const said = owners.map(ownerRefusalText);
    expect(new Set(said).size).toBe(said.length);
    expect(refusalText({ kind: "rejected", why: { kind: "teamFull" } })).toBe(TEAM_FULL_MESSAGE);
    expect(refusalText({ kind: "rejected", why: { kind: "sessionHeld" } })).toBe(sessionHeldText());
    expect(refusalText({ kind: "rejected", why: "an older build's sentence" })).toBe(ownerRefusalText({ kind: "unknown" }));
    expect(ownerRefusalText({ kind: "failed" })).not.toMatch(/Error|undefined/);
  });

  it("tell a write that did not happen from one that may still", () => {
    expect(refusalText({ kind: "journalUnavailable" })).toContain("nothing was done");
    expect(refusalText({ kind: "journalStuck" })).toContain("may still be done");
    expect(noAnswerText({ kind: "unavailable" })).toContain("nothing was done");
    expect(noAnswerText({ kind: "unknown" })).toContain("whether this was done");
  });

  it("say each way the door comes back without an answer apart from every refusal", () => {
    const said = silences.map(noAnswerText);
    expect(new Set([...said, ...refusals.map(refusalText)]).size).toBe(said.length + refusals.length);
  });

  it("word an intent's outcome by what ended it, and say nothing for one taken on", () => {
    expect(intentOutcomeText({ kind: "accepted", op: 1, minted: { workspace: null, team: null, panes: [] } })).toBeNull();
    expect(intentOutcomeText({ kind: "refused", refusal: { kind: "archived" } })).toBe(refusalText({ kind: "archived" }));
    expect(intentOutcomeText({ kind: "unanswered", reply: { kind: "unknown" } })).toBe(noAnswerText({ kind: "unknown" }));
  });

  it("say each standing fact in its own notice, and that a restart is what brings work back", () => {
    const standings: Standing[] = ["sessionsDown", "stopped"];
    const notices = standings.map(standingNotice);
    expect(new Set(notices.map((notice) => notice.title)).size).toBe(standings.length);
    expect(new Set(notices.map((notice) => notice.body)).size).toBe(standings.length);
    expect(standingNotice("sessionsDown").body).toContain("until KeepDeck restarts");
    expect(standingNotice("stopped").body).toContain("until KeepDeck restarts");
  });
});
