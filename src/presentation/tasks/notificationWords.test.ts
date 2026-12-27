import { describe, expect, it } from "vitest";
import type { AskedAct } from "../../ipc/generated/tasks/AskedAct";
import type { LogAuthor } from "../../ipc/generated/tasks/LogAuthor";
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { What } from "../../ipc/generated/tasks/What";
import { newsWords, withdrawnWords } from "./notificationWords";

const IMPL: LogAuthor = { kind: "role", address: "impl-1" };
const news = (what: What, status: TaskStatus = "todo", copiedFrom?: string) =>
  newsWords({ id: "task-12", title: "Draft", status }, { by: IMPL, what }, "web", copiedFrom);
/** One act as the line says it, and as the banner does. */
const both = (what: What, status?: TaskStatus, copiedFrom?: string) => {
  const { line, banner } = news(what, status, copiedFrom);
  return [line.what, banner.title];
};

describe("what an agent did to a task", () => {
  it("is said by where each kind of move led, but for the ways back", () => {
    // Every kind, so one the board adds is worded here before it compiles.
    const said: Record<MoveKind, [TaskStatus, string, string]> = {
      queue: ["todo", "moved task-12 to To do", "task-12 moved to To do"],
      park: ["backlog", "moved task-12 to Backlog", "task-12 moved to Backlog"],
      start: ["in-progress", "moved task-12 to In progress", "task-12 moved to In progress"],
      handIn: ["review", "moved task-12 to Review", "task-12 moved to Review"],
      sendBack: ["todo", "sent task-12 back to To do", "task-12 sent back to To do"],
      takeBack: ["in-progress", "took task-12 back", "task-12 taken back"],
      accept: ["done", "moved task-12 to Done", "task-12 moved to Done"],
      block: ["blocked", "moved task-12 to Blocked", "task-12 moved to Blocked"],
      unblock: ["in-progress", "moved task-12 to In progress", "task-12 moved to In progress"],
      reopen: ["todo", "reopened task-12", "task-12 reopened"],
      cancel: ["cancelled", "moved task-12 to Cancelled", "task-12 moved to Cancelled"],
      transfer: ["todo", "moved task-12 here", "task-12 moved here"],
    };
    const isStep = (word: string): word is MoveKind => word in said;
    for (const step of Object.keys(said).filter(isStep)) {
      const [status, line, banner] = said[step];
      expect(both({ kind: "moved", step }, status), step).toEqual([line, banner]);
    }
  });

  it("is a task put on the board, parked, copied or brought from another team", () => {
    expect(both({ kind: "created" })).toEqual(["put task-12 on the board", "task-12 put on the board"]);
    expect(both({ kind: "created" }, "backlog")).toEqual(["parked task-12 in Backlog", "task-12 parked in Backlog"]);
    expect(both({ kind: "created" }, "backlog", "task-5")).toEqual(["copied task-5 as task-12", "task-12 copied from task-5"]);
    const transfer = newsWords({ id: "task-12", title: "Draft", status: "todo" },
      { by: IMPL, what: { kind: "reassigned", from: "t1", to: "t2" } }, "web", undefined, (id) => id === "t1" ? "api" : "web");
    expect(transfer.line.what).toBe("moved task-12 from api to web");
    expect(both({ kind: "transferred", from: "keepdeck", to: "web" })).toEqual(["moved task-12 here from keepdeck", "task-12 moved here from keepdeck"]);
  });

  it("distinguishes team assignment from accepting completed work", () => {
    expect(both({ kind: "accepted" })).toEqual(["accepted task-12 for the team", "task-12 accepted for the team"]);
    expect(both({ kind: "released" })).toEqual(["returned task-12 to the project", "task-12 returned to the project"]);
  });

  it("comes with its team, its author, the task's title and where it stands — and the banner says them under its own", () => {
    const { line, banner } = news({ kind: "moved", step: "block" }, "blocked");
    expect(line).toEqual({ team: "web", who: "impl-1", what: "moved task-12 to Blocked", title: "Draft", status: "blocked" });
    expect(banner.body).toBe("web, impl-1 · Draft");
  });
});

describe("a change withdrawn", () => {
  const withdrawn = (asked: AskedAct, over: { by?: LogAuthor; tasks?: string[]; team?: string | null } = {}) =>
    withdrawnWords({ tasks: over.tasks ?? ["task-12"], by: over.by ?? IMPL, asked, refusal: { kind: "unknown-task", id: "task-12" } }, over.team === undefined ? "web" : over.team);

  it("names what was asked for", () => {
    const said: Record<AskedAct["kind"], [AskedAct, string]> = {
      move: [{ kind: "move", to: "done" }, "withdrawn: task-12 to Done"],
      edit: [{ kind: "edit" }, "withdrawn: a change to task-12"],
      create: [{ kind: "create" }, "withdrawn: task-12, a new task"],
      duplicate: [{ kind: "duplicate" }, "withdrawn: task-12, a copy"],
      transfer: [{ kind: "transfer" }, "withdrawn: task-12 to another team"],
    };
    for (const [asked, words] of Object.values(said)) {
      expect(withdrawn(asked).line.what, asked.kind).toBe(words);
      expect(withdrawn(asked).banner.title, asked.kind).toBe(words);
    }
    expect(withdrawn({ kind: "transfer" }, { tasks: ["task-3", "task-4"] }).line.what).toBe("withdrawn: task-3, task-4 to another team");
  });

  it("says why in the title's place, whose it was, and no status: nothing moved", () => {
    const own = withdrawn({ kind: "move", to: "done" }, { by: { kind: "person" } });
    expect(own.line).toMatchObject({ team: "web", who: "you", title: "No such task: task-12", status: null });
    expect(own.banner.body).toBe("web, you · No such task: task-12");
    // The board has it no more: no team to name.
    expect(withdrawn({ kind: "create" }, { team: null }).banner.body).toBe("impl-1 · No such task: task-12");
  });
});
