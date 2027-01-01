import { describe, expect, it } from "vitest";
import { WELCOME_AT_START, welcomeStep, type WelcomeState } from "./welcomeFlow";

describe("the welcome screen's steps", () => {
  const confirming: WelcomeState = { step: { kind: "confirm", dir: "/repo" }, showAll: true };

  it("seeds the draft from a recent project", () => {
    expect(welcomeStep(WELCOME_AT_START, { type: "recentProject", dir: "/repo" })).toEqual({ step: { kind: "confirm", dir: "/repo" }, showAll: false });
  });

  it("starts a blank draft and preserves it when New project is invoked again", () => {
    const draft = welcomeStep(WELCOME_AT_START, { type: "newProject" });
    expect(draft.step).toEqual({ kind: "confirm", dir: null });
    expect(welcomeStep(draft, { type: "newProject" })).toBe(draft);
  });

  it("goes back to the choice, the list as it was", () => {
    expect(welcomeStep(confirming, { type: "back" })).toEqual({ step: { kind: "choose" }, showAll: true });
    expect(welcomeStep(WELCOME_AT_START, { type: "back" })).toBe(WELCOME_AT_START);
  });

  it("shows every recent project once asked, and starts over after a workspace is made", () => {
    expect(welcomeStep(WELCOME_AT_START, { type: "showAll" }).showAll).toBe(true);
    expect(welcomeStep(confirming, { type: "reset" })).toBe(WELCOME_AT_START);
  });
});
