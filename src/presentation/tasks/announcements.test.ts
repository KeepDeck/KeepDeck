import { describe, expect, it } from "vitest";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { Delta } from "../../ipc/generated/tasks/Delta";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { LogAuthor } from "../../ipc/generated/tasks/LogAuthor";
import type { News } from "../../ipc/generated/tasks/News";
import type { Weight } from "../../ipc/generated/tasks/Weight";
import type { What } from "../../ipc/generated/tasks/What";
import { announcementsOf } from "./announcements";
import { heldAt } from "./published.test-support";

const names = (teamId: string | null) => (teamId === null ? "No team" : teamId === "team-1" ? "api" : "web");
type DeltaMessage = Extract<Published, { kind: "delta" }>;
const deltaAt = (life: number, to: number): DeltaMessage => {
  const found = heard.find((message) => message.kind === "delta" && message.life === life && message.to === to);
  if (found?.kind !== "delta") throw new Error(`no Delta of life ${life} to ${to}`);
  return found;
};
/** What a Delta announces, on the board it carried the page to. */
const said = (delta: Delta) => announcementsOf({ kind: "delta", project: "ws-1", delta }, heldAt(delta.life, delta.to).board, names);
const LEAD: LogAuthor = { kind: "role", address: "lead" };
const told = (task: string, what: What, weight: Weight): News => ({ task, by: LEAD, what, weight });
/** Life 3 at 13, the epic task-6 over task-1 and task-7, with `news`. */
const saying = (...news: News[]) => said({ ...deltaAt(3, 13), news });

describe("the board's announcements", () => {
  it("say each piece of news in its task's slot, history in one of its own: it never takes the place of news not read", () => {
    const blocked = told("uid-1", { kind: "moved", step: "block" }, "urgent");
    const accepted = told("uid-1", { kind: "moved", step: "accept" }, "news");
    const started = told("uid-1", { kind: "moved", step: "start" }, "history");
    expect(saying(blocked, accepted, started).map(({ slot, taskId, weight, severity, words }) => [slot, taskId, weight, severity, words.banner.title])).toEqual([
      // The slot is the board's as well as the task's: the center is the app's.
      ["tasks:ws-1:uid-1", "task-1", "urgent", "warning", expect.stringMatching(/^task-1 moved to /)],
      ["tasks:ws-1:uid-1", "task-1", "news", "info", expect.stringMatching(/^task-1 moved to /)],
      ["tasks:ws-1:uid-1:history", "task-1", "history", "info", expect.stringMatching(/^task-1 moved to /)],
    ]);
  });

  it("say who put a task on the board, with a pause of its own: a plan is one banner, and silences nothing else", () => {
    const [made] = saying(told("uid-1", { kind: "created" }, "news"));
    expect(made.words.line).toMatchObject({ team: expect.stringMatching(/^(api|web)$/), who: "lead", what: "put task-1 on the board" });
    expect(made.pause).toEqual({ key: "tasks:ws-1:created", ms: 60_000 });
    expect(saying(told("uid-1", { kind: "moved", step: "accept" }, "news"))[0].pause).toBeUndefined();
  });

  it("keep the author's team in history when the task has returned to the project", () => {
    const by: LogAuthor = { kind: "role", address: "lead", teamId: "team-2" };
    const [released] = saying({ ...told("uid-site", { kind: "released" }, "history"), by });
    expect(released).toMatchObject({
      taskId: "task-3",
      slot: "tasks:ws-1:uid-site:history",
      weight: "history",
      words: { line: { team: "No team", who: "lead · web", what: "returned task-3 to the project" } },
    });
  });

  it("say a task handed over by the teams' names as they were then", () => {
    const [handed] = saying(told("uid-epic", { kind: "transferred", from: "api", to: "web" }, "history"));
    expect([handed.taskId, handed.words.line.what]).toEqual(["task-6", "moved task-6 here from api"]);
  });

  it("say nothing of a task the board shown no longer holds, nor of a Delta with no news", () => {
    expect(saying(told("uid-gone", { kind: "created" }, "news"))).toEqual([]);
    // What the person did is no news: the board says none.
    expect(said(deltaAt(3, 6))).toEqual([]);
  });

  it("say a change withdrawn, what it was about and why, on the team of a task the board has", () => {
    const withdrawn = heard.find((message) => message.kind === "withdrawn");
    if (withdrawn?.kind !== "withdrawn") throw new Error("the lives withdraw a change");
    const announced = announcementsOf({ kind: "withdrawn", project: "ws-1", life: withdrawn.life, notices: withdrawn.notices }, null, names);
    expect(announced).toEqual([
      {
        slot: "tasks:ws-1:withdrawn:2:1",
        taskId: "task-2",
        weight: "urgent",
        severity: "warning",
        words: {
          line: { team: null, who: "you", what: "withdrawn: a change to task-2", title: "No such task: task-2", status: null },
          banner: { title: "withdrawn: a change to task-2", body: "you · No such task: task-2" },
        },
      },
    ]);
    const about = withdrawn.notices.map((notice) => ({ ...notice, tasks: ["task-1"] }));
    const [known] = announcementsOf({ kind: "withdrawn", project: "ws-1", life: 3, notices: about }, heldAt(3, 13).board, names);
    expect(known.words.line.team).toBe("api");
  });

  it("say nothing of a Board, a life gone, or a Delta with no board to read it on", () => {
    const board = heard.find((message) => message.kind === "board");
    if (board?.kind !== "board") throw new Error("a Board among the lives");
    const view = { project: "ws-1", life: board.life, version: board.version, stage: { kind: "loading" as const } };
    expect(announcementsOf({ kind: "board", project: "ws-1", view }, null, names)).toEqual([]);
    expect(announcementsOf({ kind: "gone", project: "ws-1", life: 1 }, null, names)).toEqual([]);
    expect(announcementsOf({ kind: "delta", project: "ws-1", delta: { ...deltaAt(3, 6), news: [told("uid-1", { kind: "created" }, "news")] } }, null, names)).toEqual([]);
  });
});
