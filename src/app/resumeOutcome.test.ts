import { describe, expect, it, vi } from "vitest";
import type { AgentInfo } from "../domain/agents";
import type { Project } from "../domain/deck";
import type { ResumeOutcome } from "../domain/lifecycle";
import { createProjectInstance } from "../domain/projectInstance";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import { askForPaneBack } from "./resumeOutcome";

const AGENTS: AgentInfo[] = [
  {
    id: "claude",
    label: "Claude",
    command: "claude",
    features: [],
    installed: true,
    path: "/c",
  },
];

const deck = (): Project[] => [
  seatOnRoot({
    id: "ws-1",
    instance: createProjectInstance(),
    name: "ws",
    folders: [{ id: "root", path: "/repo" }],
    worktreeBaseDir: null,
    panes: [{ id: "pane-1", agentType: "claude" }],
  }),
];

describe("askForPaneBack", () => {
  it("answers null when the pane is coming back", async () => {
    const resume = vi.fn(async (): Promise<ResumeOutcome> => ({ kind: "resuming" }));
    expect(await askForPaneBack(resume, deck(), AGENTS, "ws-1", "pane-1")).toBeNull();
    expect(resume).toHaveBeenCalledOnce();
  });

  it("names the pane from the deck as it stood BEFORE the request", async () => {
    // The request can change the very pane the sentence is about — a resume
    // that lands moves it out of the state the label described. Reading after
    // would name whatever the deck became.
    const projects = deck();
    const resume = vi.fn(async (): Promise<ResumeOutcome> => {
      projects[0].panes = [];
      return { kind: "blocked", why: "gone" };
    });

    expect(await askForPaneBack(resume, projects, AGENTS, "ws-1", "pane-1")).toBe(
      "Claude 1 is no longer open.",
    );
  });

  it("falls back to a generic name for a pane that is already gone", async () => {
    const resume = vi.fn(async (): Promise<ResumeOutcome> => ({ kind: "blocked", why: "gone" }));
    expect(await askForPaneBack(resume, [], AGENTS, "ws-1", "pane-1")).toBe(
      "That agent is no longer open.",
    );
  });
});
