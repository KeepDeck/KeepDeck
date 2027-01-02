// @vitest-environment happy-dom
import { act, createElement, useLayoutEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { details } from "../../ipc/generated/tasks/feedExamples";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { TasksBy } from "../../domain/deck";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Task } from "../../ipc/generated/tasks/Task";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import { focusAfter, type BoardTarget, type TaskFocus } from "../../presentation/tasks/dialogState";
import type { Written } from "../../presentation/tasks/actRefusal";
import { heldAt, shownAt } from "../../presentation/tasks/published.test-support";
import type { StoreStatus } from "../../ipc/generated/tasks/StoreStatus";
import type { TaskRefusal } from "../../ipc/generated/tasks/TaskRefusal";
import { PERSON, notReadWords } from "../../presentation/tasks/refusalWords";
import { restoreView, savingBanner } from "../../presentation/tasks/words";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { createDragManager, DragManagerProvider } from "../../ui/dragManager";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { createBoardFeed } from "./boardFeed";
import { exampleDetails, teamedProjects } from "./testSupport";
import type { PaneDoors } from "./tasksDoors";
import { teamRoster } from "./boardCaller";
import { createBoardMemory } from "./boardMemory";
import { useBoardDialog, type BoardAccess, type BoardDialog, type BoardDoors } from "./useBoardDialog";

// The dialog's hook over the feed, fed the board's real lives
// (`feedExamples.ts`), its doors doubled at the IPC edge.

const settingsStore = vi.hoisted(() => ({ current: null as Settings | null }));
vi.mock("../useSettings", async () => (await import("../testing")).settingsHooksOver(settingsStore));
const openArtifact = vi.hoisted(() => vi.fn(async (): Promise<unknown> => "http://x"));
vi.mock("../artifacts/useArtifactOpener", () => ({ useArtifactOpener: () => openArtifact }));

const PROJECT = "ws-1";
const artifactReads: ArtifactsRegistryReadPort = { list: async () => [], versions: async () => [] };
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** Task-1's view at 1@9. */
function taskOneAt9() {
  const view = heldAt(1, 9).snapshot.tasks.find((task) => task.head.id === "task-1");
  if (!view) throw new Error("task-1 at 1@9");
  return view;
}

/** A task as an intent's answer holds it, made from task-1's view at 1@9. */
function touched(id: string): Task {
  return { ...taskOneAt9().head, id, kind: "task", body: "", briefs: [], comments: [], log: [] };
}

const applied = (made?: string): Asked => ({
  kind: "applied",
  rev: 1,
  storeRev: 1,
  unsaved: null,
  retrying: true,
  tasks: made === undefined ? [] : [{ task: touched(made), changed: [] }],
  notCarried: [],
});

let host: HTMLDivElement;
let root: Root;
let shown: BoardDialog | null;
let focus: TaskFocus | null;
/** What the list is grouped by. */
let by: TasksBy;
/** Task `taskId` of the project the dialog is shown first. */
const on = (taskId: string): TaskFocus => ({ projectId: "ws-1", taskId });
/** The same, asked for expanded. */
const expanded = (taskId: string): TaskFocus => ({ ...on(taskId), expanded: true });
/** Every frame the hook rendered: its open task, that task's brief, and whether it is expanded. */
let frames: { id: string | null; body: string | null; wide: boolean }[];
/** Pressed the moment a frame is on the page, before what waits for its paint. */
let pressedAtOnce: (() => void) | null;

beforeEach(() => {
  settingsStore.current = DEFAULT_SETTINGS;
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  shown = null;
  focus = null;
  by = "status";
  frames = [];
  pressedAtOnce = null;
});
afterEach(() => {
  act(() => root.unmount());
});

/** The feed, its channel, the doors' asks, and the dialog's hook mounted on
 * ws-1 over them. */
function mounted(answer: (op: Op) => Promise<Asked> = async () => applied(), doors: Partial<BoardDoors> = {}, target: BoardTarget | null = null) {
  const channel: { send: ((message: Published) => void) | null } = { send: null };
  const opens: string[] = [];
  const feed = createBoardFeed({
    subscribe: (onPublished) => {
      channel.send = onPublished;
      return Promise.resolve();
    },
    open: (project) => {
      opens.push(project);
      return Promise.resolve(1);
    },
    warn: vi.fn(),
  });
  void feed.start();
  const intents: { source: unknown; actor: unknown; roster: string[]; op: Op }[] = [];
  const reads: { id: string; read: PageRead }[] = [];
  const warn = vi.fn();
  const tries = vi.fn(() => Promise.resolve());
  const access: BoardAccess = {
    feed,
    open: tries,
    doors: {
      intent: (source, actor, roster, op) => {
        intents.push({ source, actor, roster, op });
        return answer(op);
      },
      task: (project, id, read) => {
        reads.push({ id, read });
        // Answer from the current snapshot. Older answers are retried.
        if (read.kind === "details") return exampleDetails(feed, project, id);
        const view = feed.view(project);
        if (!view || read.kind !== "candidates") return new Promise(() => {});
        return Promise.resolve({ life: view.life, version: view.version, rev: null, answer: { kind: "candidates", candidates: { offered: ["task-2"], refused: [] } } });
      },
      newBlockers: () => new Promise(() => {}),
      search: () => new Promise(() => {}),
      paletteSearch: () => new Promise(() => {}),
      measure: (_field, text) => Promise.resolve({ kept: text.length, cap: 120, problem: null }),
      measureLabel: (text) => Promise.resolve({ kept: text, problem: null }),
      status: () => Promise.resolve({ kind: "ready" }),
      restoreBackup: () => Promise.resolve(),
      startEmpty: () => Promise.resolve(),
      ...doors,
    },
    memory: createBoardMemory(feed),
    warn,
  };
  let project = teamedProjects()[0];
  let door: { target: BoardTarget | null; stageTeam: string | null } = { target, stageTeam: "team-1" };
  const onClose = vi.fn();
  const onGroups = vi.fn();
  const panes = { goTo: vi.fn(), typeInto: vi.fn<PaneDoors["typeInto"]>(async () => "taken") };
  function Probe() {
    shown = useBoardDialog(
      access,
      project,
      door,
      focus,
      (projectId, taskId) => {
        focus = focusAfter(focus, projectId, taskId);
        render();
      },
      onClose,
      panes,
      1_000,
      artifactReads,
      { by, onBy: vi.fn(), epics: [], onEpics: vi.fn(), groups: {}, onGroups },
      { uids: [], onChange: vi.fn() },
      { current: null },
    );
    frames.push({ id: shown.detail?.id ?? null, body: shown.detail?.body ?? null, wide: shown.wide });
    useLayoutEffect(() => pressedAtOnce?.());
    return null;
  }
  // The page's one drag manager, as the app's root hands it.
  const drags = createDragManager();
  const render = () => act(() => root.render(createElement(DragManagerProvider, { manager: drags }, createElement(Probe))));
  const send = (message: Published) => act(() => channel.send?.(message));
  render();
  /** Team `teamId` left the project. */
  const disband = (teamId: string) => {
    project = { ...project, teams: project.teams?.filter((team) => team.id !== teamId) };
    render();
  };
  /** Tasks closed, and opened again by a door that names `by`. */
  const reopened = (by: { target?: BoardTarget; stageTeam?: string; focus?: TaskFocus } = {}) => {
    act(() => root.unmount());
    root = createRoot(host);
    focus = by.focus ?? null;
    door = { target: by.target ?? null, stageTeam: by.stageTeam ?? null };
    render();
  };
  return { feed, tries, send, opens, intents, reads, warn, render, onClose, onGroups, panes, disband, reopened };
}

/** The Board shown at 1@9, its saving owed for the store being busy. */
function owedAt9(): Published {
  const message = shownAt(1, 9);
  if (message.kind !== "board" || message.stage.kind !== "ready") throw new Error("a ready board at 1@9");
  const saving = { kind: "owed" as const, fault: { code: "busy" as const }, store: null, retrying: true };
  return { ...message, stage: { ...message.stage, board: { ...message.stage.board, saving } } };
}

const dialog = (): BoardDialog => {
  if (shown === null) throw new Error("the hook is not mounted");
  return shown;
};

describe("the board dialog over the feed", () => {
  it("shows the board the feed holds, opening it once the boards are open", async () => {
    const { feed, send, opens, tries } = mounted();
    // Boards not open are tried again for who came to see them.
    expect(tries).toHaveBeenCalledTimes(1);
    expect(opens).toEqual([]);
    expect(dialog().ladder).toEqual({ kind: "opening" });
    act(() => feed.opened());
    expect(opens).toEqual([PROJECT]);
    expect(dialog().ladder).toEqual({ kind: "loading" });
    send(shownAt(1, 9));
    expect(dialog().ladder).toEqual({ kind: "board" });
    expect(dialog().listKey).toBe("team-1");
    expect(dialog().listItems.some((item) => item.kind === "row" && item.key === "task-1")).toBe(true);
    await settle();
  });

  describe("the place in the list a task is come back to", () => {
    const place = { key: "task-2", by: 3, group: null, top: 340 };
    /** The board at 1@9, and task-3 of another team. */
    const opened = () => {
      by = "parent";
      const rig = mounted();
      act(() => rig.feed.opened());
      const message = shownAt(1, 9);
      if (message.kind !== "board" || message.stage.kind !== "ready") throw new Error("a ready board at 1@9");
      const { board } = message.stage;
      const [one] = board.tasks;
      const theirs = { ...one, head: { ...one.head, id: "task-3", uid: "uid-3", teamId: "team-2" } };
      rig.send({ ...message, stage: { ...message.stage, board: { ...board, tasks: [...board.tasks, theirs] } } });
      return rig;
    };
    const open = (id: string) => act(() => dialog().openTask(id));
    const walk = (step: "back" | "forward") => act(() => dialog().walk(step));

    it("is the one it was left at in the same list, and none in one of another top or view", async () => {
      const { render } = opened();
      act(() => dialog().startAt("uid-1"));
      open("task-1");
      act(() => dialog().onListPlace(place));
      open("task-2");
      walk("back");
      expect([dialog().openId, dialog().returned?.list]).toEqual(["task-1", place]);
      walk("forward");
      act(() => dialog().startAt("uid-4"));
      walk("back");
      expect([dialog().openId, dialog().returned?.list]).toEqual(["task-1", null]);
      // Of all the tasks in either view.
      act(() => dialog().goUp(null));
      act(() => dialog().onListPlace(place));
      open("task-2");
      by = "status";
      render();
      walk("back");
      expect([dialog().openId, dialog().returned?.list]).toEqual(["task-1", null]);
      await settle();
    });

    it("is found again from another team's list, in one narrowed over its top", async () => {
      opened();
      act(() => dialog().startAt("uid-1"));
      act(() => dialog().pickLabel("docs"));
      open("task-1");
      act(() => dialog().onListPlace(place));
      open("task-3");
      expect(dialog().listKey).toBe("team-2");
      walk("back");
      expect([dialog().listKey, dialog().returned?.list]).toEqual(["team-1", place]);
      await settle();
    });
  });

  it("keeps the board and its open card when the team chosen is gone", async () => {
    const { feed, send } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().select("task-1"));
    act(() => dialog().selectTeam("team-gone"));
    expect([dialog().listKey, dialog().openId]).toEqual(["team-1", "task-1"]);
    act(() => dialog().selectTeam("team-2"));
    expect([dialog().listKey, dialog().openId]).toEqual(["team-2", null]);
    await settle();
  });

  it("asks every act as the person, on the team on screen, and says a refusal until an act lands", async () => {
    const refusal = { kind: "blank", field: "title" } as const;
    let refuse = true;
    const { feed, send, intents } = mounted(async () => (refuse ? { kind: "refused", refusal } : applied()));
    act(() => feed.opened());
    send(shownAt(1, 9));
    let taken: Written | undefined;
    await act(async () => {
      taken = await dialog().rename("task-1", "");
    });
    expect(taken).toEqual({ ok: false, why: { kind: "refused", refusal } });
    expect(intents[0]).toEqual({
      source: { project: PROJECT },
      actor: { kind: "user" },
      roster: ["lead", "impl-1", "impl-2"],
      op: { kind: "change", expectedAssignmentV: taskOneAt9().head.assignmentV, id: "task-1", changes: [{ kind: "title", to: "" }] },
    });
    expect(dialog().refusal).toEqual({ act: "task", taskId: "task-1", field: "title", why: { kind: "refused", refusal } });
    refuse = false;
    await act(async () => {
      dialog().move("task-1", "in-progress");
      await Promise.resolve();
    });
    await settle();
    expect(intents[1]?.op).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "status", to: "in-progress" }] });
    expect(dialog().refusal).toBeNull();
  });

  it("holds a refusal by the task touched, and lets it go as the person moves on — but not one that comes after", async () => {
    const refusal = { kind: "self-blocker" } as const;
    const answers: ((asked: Asked) => void)[] = [];
    focus = on("task-1");
    const { feed, send, intents } = mounted(() => new Promise((resolve) => void answers.push(resolve)));
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => void dialog().pick("task-1", "blocks", "task-2", false));
    // The change is the other task's; the refusal is of the card's own field.
    expect(intents[0]?.op).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [{ kind: "addBlocker", id: "task-1" }] });
    await act(async () => answers[0]?.({ kind: "refused", refusal }));
    const held = { act: "task", taskId: "task-1", field: "blocks", why: { kind: "refused", refusal } };
    expect(dialog().refusal).toEqual(held);
    act(() => dialog().select("task-2"));
    expect(dialog().refusal).toBeNull();
    act(() => void dialog().pick("task-2", "label", "docs", false));
    act(() => dialog().select("task-1"));
    await act(async () => answers[1]?.({ kind: "refused", refusal }));
    expect(dialog().refusal).toEqual({ ...held, taskId: "task-2", field: "label" });
    act(() => dialog().dismissRefusal());
    expect(dialog().refusal).toBeNull();
    await settle();
  });

  it("shows a failure to open an artifact on the card", async () => {
    focus = on("task-1");
    const { feed, send, warn } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    openArtifact.mockRejectedValueOnce(new Error("the server is gone"));
    act(() => dialog().openArtifact("task-1", "kd-a"));
    await settle();
    expect(dialog().refusal).toEqual({ act: "task", taskId: "task-1", field: "artifact", why: { kind: "artifact-not-opened" } });
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the server is gone"));
  });

  it("closes a role picker opened in search when the found task leaves its team", async () => {
    focus = on("task-1");
    const { feed, send, intents } = mounted();
    act(() => feed.opened());
    send(shownAt(2, 14));
    const found = present(heldAt(2, 14).snapshot.tasks.find((task) => task.head.id === "task-3"), "task-3");
    act(() => dialog().pickInSpotlight({ kind: "step", open: {
      task: null,
      layer: { kind: "found", id: found.head.id, layer: { kind: "palette", palette: "assignee" } },
      back: { text: found.head.id, row: found.head.uid },
    } }));
    expect(dialog().found?.layer).toEqual({ kind: "palette", palette: "assignee" });
    send(shownAt(2, 15));
    expect(dialog().found).toBeNull();
    expect(dialog().openId).toBe("task-1");
    expect(intents).toEqual([]);
    await settle();
    expect(dialog().detail?.body).toBe("Two pages.");
  });

  it("keeps a released task open and writable after the last team disbands", async () => {
    focus = on("task-3");
    const { feed, send, disband, intents, onGroups } = mounted(undefined, {}, { projectId: PROJECT, teamId: "team-2" });
    act(() => feed.opened());
    send(shownAt(2, 14));
    expect([dialog().listKey, dialog().openId]).toEqual(["team-2", "task-3"]);
    disband("team-1");
    disband("team-r");
    disband("team-2");
    expect(dialog().openId).toBe("task-3");
    send(shownAt(2, 15));
    expect([dialog().listKey, dialog().openId]).toEqual(["all", "task-3"]);
    await act(async () => void (await dialog().comment("task-3", "hi")));
    expect(intents[0]).toMatchObject({ roster: [], op: { kind: "change", id: "task-3", expectedAssignmentV: 1 } });
    act(() => dialog().selectTeam("none"));
    act(() => dialog().fold("todo"));
    expect(onGroups).not.toHaveBeenCalled();
    expect(dialog().folds.kept.has("todo")).toBe(true);
    expect(dialog().ladder.kind).toBe("board");
    act(() => dialog().compose());
    act(() => dialog().changeDraft((now) => ({ ...now, title: "Next" })));
    act(() => dialog().create());
    await settle();
    expect(intents[1]).toMatchObject({ roster: [], op: { kind: "create", task: { assignment: "none", title: "Next" } } });
    if (intents[1].op.kind === "create") {
      expect(intents[1].op.task).not.toHaveProperty("teamId");
      expect(intents[1].op.task).not.toHaveProperty("assignee");
    }
  });

  it("a confirm over the open task goes with its answer, before the board's, and with an Escape that leaves the task", async () => {
    focus = on("task-1");
    const { feed, send, onClose } = mounted(() => new Promise(() => {}));
    act(() => feed.opened());
    send(shownAt(1, 9));
    const answers: (() => void)[] = [() => dialog().escape(), () => void dialog().duplicate("task-1", 0)];
    for (const answer of answers) {
      act(() => void dialog().openLayer("task-1", { kind: "transfer", team: "team-2" }));
      expect(dialog().layer).toEqual({ kind: "transfer", team: { value: "team-2", label: "web" } });
      act(answer);
      expect(dialog().layer).toBeNull();
      expect(dialog().detail?.id).toBe("task-1");
    }
    expect(onClose).not.toHaveBeenCalled();
    await settle();
  });

  it("a team change needs no subtree plan and keeps its confirmation open on refusal", async () => {
    focus = on("task-1");
    let answer: (asked: Asked) => void = () => {};
    const { feed, send, reads } = mounted(() => new Promise((resolve) => (answer = resolve)));
    act(() => feed.opened());
    send(shownAt(1, 9));
    const plans = () => reads.filter(({ read }) => read.kind === "plan");
    act(() => void dialog().openLayer("task-1", { kind: "transfer", team: null }));
    expect(plans()).toEqual([]);
    act(() => void dialog().openLayer("task-1", { kind: "transfer", team: "team-2" }));
    expect(plans()).toEqual([]);
    act(() => dialog().transfer("task-1", "team-2", 0));
    expect(dialog().transferring).toBe(true);
    await act(async () => answer({ kind: "refused", refusal: { kind: "transfer-same-team" } }));
    expect(dialog().transferring).toBe(false);
    expect(dialog().layer).toEqual({ kind: "transfer", team: { value: "team-2", label: "web" } });
    expect(dialog().refusal).toMatchObject({ taskId: "task-1", field: "transfer" });
    await settle();
  });

  it("returns one task with the version from the confirmation", async () => {
    focus = on("task-1");
    const { feed, send, intents } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().transfer("task-1", "none", 7));
    await settle();
    expect(intents[0]?.op).toEqual({ kind: "reassignTeam", id: "task-1", to: null, expectedAssignmentV: 7 });
    expect(dialog().openId).toBe("task-1");
  });

  it("a transfer answered late leaves open the card the person has gone on to", async () => {
    let answer: (asked: Asked) => void = () => {};
    const { feed, send } = mounted(() => new Promise((done) => (answer = done)));
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().select("task-1"));
    act(() => dialog().transfer("task-1", "team-2", 0));
    act(() => dialog().select("task-2"));
    await act(async () => answer(applied()));
    expect(dialog().openId).toBe("task-2");
  });

  it("a transfer whose team is gone asks nothing: an Escape is the card's then", async () => {
    focus = on("task-1");
    const { feed, send, onClose, disband } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => void dialog().openLayer("task-1", { kind: "transfer", team: "team-2" }));
    disband("team-2");
    expect(dialog().layer).toBeNull();
    act(() => dialog().escape());
    expect(dialog().detail).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    await settle();
  });

  it("tells the card whether the artifacts feature is on", async () => {
    focus = on("task-1");
    const { feed, send, render } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    await settle();
    expect(dialog().detail?.attachEmpty?.text).toBe("Artifacts are off");
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    render();
    await settle();
    expect(dialog().detail?.attachEmpty?.text).toBe("none");
  });

  it("opens the copy it made and the task it created, and keeps the panel open on a handover", async () => {
    const { feed, send, intents } = mounted(async (op) => applied(op.kind === "duplicate" ? "task-9" : op.kind === "create" ? "task-10" : undefined));
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().duplicate("task-1", 0));
    await settle();
    expect(intents[0]?.op).toMatchObject({ kind: "duplicate", id: "task-1" });
    expect(focus).toEqual(on("task-9"));
    act(() => dialog().compose());
    act(() => dialog().changeDraft((now) => ({ ...now, title: "Ship it" })));
    act(() => dialog().create());
    await settle();
    expect(intents[1]?.op).toMatchObject({
      kind: "create",
      task: { title: "Ship it", body: "", assignee: null, priority: "normal", status: "todo", teamId: "team-1" },
    });
    expect(focus).toEqual(on("task-10"));
    act(() => dialog().select("task-1"));
    act(() => dialog().transfer("task-1", "team-2", 0));
    await settle();
    expect(intents[2]?.op).toEqual({ kind: "reassignTeam", id: "task-1", to: "team-2", expectedAssignmentV: 0 });
    expect(focus).toEqual(on("task-1"));
  });

  it.each([
    ["task-1", false],
    ["task-2", true],
  ])("says of %s just made whether it waits: task-2 waits on task-1", async (made, waits) => {
    const { feed, send, render } = mounted(async () => applied(made));
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().compose());
    act(() => dialog().changeDraft((now) => ({ ...now, title: "Ship it" })));
    act(() => dialog().create());
    await settle();
    render();
    expect(dialog().handOver).toEqual({ assignee: null, waits });
  });

  it("drags a row to where the board says the person may move it", () => {
    const { feed, send } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    const { moves } = taskOneAt9().facts;
    expect(moves.length).toBeGreaterThan(1);
    act(() => dialog().pressRow(pointerEvent("pointerdown"), "task-1", { width: 100, offsetX: 0, offsetY: 0 }));
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 40, clientY: 40 })));
    const drag = dialog().drag;
    expect(drag.kind).toBe("dragging");
    expect(drag.kind === "dragging" ? [...drag.targets] : null).toEqual(moves);
  });

  it("asks the board for a drop on a group that refused the row at its lift, and says what it answers now", async () => {
    // At the lift the board refuses for task-1, still open; at the drop for another.
    const refusal: TaskRefusal = { kind: "epic-has-open-work", id: "task-6", open: [{ id: "task-7", status: "review" }] };
    const { feed, send, intents } = mounted(async () => ({ kind: "refused", refusal }));
    act(() => feed.opened());
    send(shownAt(3, 4));
    act(() => dialog().pressRow(pointerEvent("pointerdown"), "task-6", { width: 100, offsetX: 0, offsetY: 0 }));
    act(() => void window.dispatchEvent(pointerEvent("pointermove", { clientX: 40, clientY: 40 })));
    act(() => dialog().hoverGroup("done"));
    act(() => void window.dispatchEvent(pointerEvent("pointerup", { clientX: 40, clientY: 40 })));
    await settle();
    expect(intents.map(({ op }) => op)).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-6", changes: [{ kind: "status", to: "done" }] }]);
    expect(dialog().refusal).toEqual({ act: "task", taskId: "task-6", field: "status", why: { kind: "refused", refusal } });
  });

  it("reads the open task's details through the board's door", async () => {
    focus = on("task-1");
    const { feed, send, reads, render } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    render();
    await settle();
    expect(reads.filter((one) => one.read.kind === "details").map((one) => one.id)).toEqual(["task-1"]);
    const body = details.find((one) => one.life === 1 && one.version === 9 && one.task.id === "task-1")?.task.body;
    expect(dialog().detail?.id).toBe("task-1");
    expect(JSON.stringify(dialog().detail)).toContain(JSON.stringify(body).slice(1, -1));
  });

  it("a task asked for from outside puts the spotlight away, the open one too, and a redraw or the board published again does not", async () => {
    focus = on("task-1");
    const { feed, send, render } = mounted();
    const open = () => [dialog().detail?.id, dialog().spotlight === null ? null : "spotlight"];
    act(() => feed.opened());
    send(shownAt(1, 9));
    await settle();
    act(() => dialog().openSpotlight());
    expect(open()).toEqual(["task-1", "spotlight"]);
    render();
    send(shownAt(1, 9));
    await settle();
    expect(open()).toEqual(["task-1", "spotlight"]);
    focus = on("task-1");
    render();
    expect(open()).toEqual(["task-1", null]);
    act(() => dialog().openSpotlight());
    focus = on("task-2");
    render();
    expect(open()).toEqual(["task-2", null]);
  });

  describe("a task asked for expanded", () => {
    const seen = () => [dialog().openId, dialog().wide];
    /** The board at 1@9 over what the dialog is on. */
    const opened = () => {
      const rig = mounted();
      act(() => rig.feed.opened());
      rig.send(shownAt(1, 9));
      return rig;
    };

    it("is so from the first frame it is in, and back to the list by Collapse and by Escape, where the next opens beside it", async () => {
      for (const back of [() => dialog().toggleWide(), () => dialog().escape()]) {
        focus = expanded("task-1");
        const { onClose } = opened();
        expect(frames.filter(({ id, wide }) => id !== null && !wide)).toEqual([]);
        expect(seen()).toEqual(["task-1", true]);
        act(back);
        expect(seen()).toEqual(["task-1", false]);
        act(() => dialog().select("task-2"));
        expect(seen()).toEqual(["task-2", false]);
        expect(onClose).not.toHaveBeenCalled();
        act(() => root.unmount());
        root = createRoot(host);
        frames = [];
      }
      await settle();
    });

    it("hears a press made as soon as the card is there: Escape, Collapse and the close", async () => {
      const { render } = opened();
      for (const [press, then] of [
        [() => dialog().escape(), ["task-1", false]],
        [() => dialog().toggleWide(), ["task-1", false]],
        [() => dialog().close(), [null, false]],
      ] as const) {
        pressedAtOnce = () => {
          if (dialog().openId === null) return;
          pressedAtOnce = null;
          press();
        };
        focus = expanded("task-1");
        render();
        await settle();
        expect([pressedAtOnce, ...seen()]).toEqual([null, ...then]);
        act(() => dialog().close());
      }
    });

    it("leaves nothing for the next one: closed, or its board shown anew after a Collapse, the list is beside", async () => {
      focus = expanded("task-1");
      const { render } = opened();
      act(() => dialog().close());
      act(() => dialog().select("task-2"));
      expect(seen()).toEqual(["task-2", false]);
      focus = expanded("task-1");
      render();
      act(() => dialog().toggleWide());
      // Another project came on screen and went: the board mounts again.
      act(() => root.unmount());
      root = createRoot(host);
      render();
      expect(seen()).toEqual(["task-1", false]);
      await settle();
    });

    it("comes so over an open board too: over the list, another task, its own card, the form and the spotlight", async () => {
      const { render } = opened();
      const asked = async (id: string) => {
        frames = [];
        focus = expanded(id);
        render();
        await settle();
        expect(frames.filter((frame) => frame.id === id && !frame.wide)).toEqual([]);
        expect([...seen(), dialog().composing, dialog().spotlight]).toEqual([id, true, false, null]);
        act(() => dialog().toggleWide());
      };
      await asked("task-1");
      await asked("task-2");
      await asked("task-2");
      act(() => dialog().compose());
      act(() => dialog().changeDraft((now) => ({ ...now, title: "Half a thought" })));
      await asked("task-1");
      act(() => dialog().openSpotlight());
      await asked("task-2");
      act(() => dialog().compose());
      expect(dialog().draft?.title).toBe("Half a thought");
      await settle();
    });

    it("leaves the confirm open on its card up", async () => {
      focus = on("task-1");
      const { render } = opened();
      act(() => void dialog().openLayer("task-1", { kind: "duplicate" }));
      focus = expanded("task-1");
      render();
      expect([...seen(), dialog().layer?.kind]).toEqual(["task-1", true, "duplicate"]);
      await settle();
    });

    it("fills nothing when the board has no such task, and the one opened there then is beside the list", async () => {
      focus = expanded("task-99");
      opened();
      expect(seen()).toEqual([null, false]);
      expect(dialog().ladder).toEqual({ kind: "board" });
      act(() => dialog().select("task-1"));
      expect(seen()).toEqual(["task-1", false]);
      await settle();
    });
  });

  it("never shows one task's details on another's panel, not for a frame", async () => {
    focus = on("task-1");
    const { feed, send, render } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    render();
    await settle();
    expect(dialog().detail?.body).toBe("Two pages.");
    focus = on("task-2");
    render();
    await settle();
    expect(frames.filter((frame) => frame.id === "task-2" && frame.body === "Two pages.")).toEqual([]);
    expect(dialog().detail?.id).toBe("task-2");
  });

  it("offers a picker what the board answered it once it is up", async () => {
    focus = on("task-1");
    const { feed, send, render } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    render();
    await settle();
    const answered = () => dialog().detail?.palette("blocks").read;
    expect(answered()).toBe(false);
    act(() => void dialog().openLayer("task-1", { kind: "palette", palette: "blocks" }));
    await settle();
    expect(answered()).toBe(true);
  });

  it("says what the board owes its store, from the board it holds", () => {
    const { feed, send } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    expect(dialog().saving).toBeNull();
    send(owedAt9());
    const board = owedAt9();
    expect(dialog().saving).toEqual(board.kind === "board" && board.stage.kind === "ready" ? savingBanner(board.stage.board.saving) : null);
    expect(dialog().saving).not.toBeNull();
  });

  it("sends each act's change as the board takes it", async () => {
    const { feed, send, intents } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    await act(async () => {
      void dialog().pick("task-1", "blocked-by", "task-2", false);
      void dialog().pick("task-1", "blocks", "task-2", false);
      void dialog().pick("task-1", "assignee", "", false);
      dialog().setPriority("task-1", "high");
      await dialog().pick("task-1", "label", "docs", false);
    });
    expect(intents.map((one) => one.op)).toEqual([
      { kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "addBlocker", id: "task-2" }] },
      { kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [{ kind: "addBlocker", id: "task-1" }] },
      { kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "assign", assignee: null }] },
      { kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "priority", to: "high" }] },
      { kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "addLabel", label: "docs" }] },
    ]);
  });

  it("folds a status group for the team on screen, from what stands there, and writes no setting", () => {
    const { feed, send, onGroups } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().fold("todo"));
    expect(onGroups.mock.calls).toEqual([["team-1", ["backlog", "todo", "done", "cancelled"]]]);
    act(() => dialog().selectTeam("team-2"));
    act(() => dialog().fold("done"));
    expect(onGroups).toHaveBeenLastCalledWith("team-2", ["backlog", "cancelled"]);
    expect(settingsStore.current?.tasksBoard).toEqual(DEFAULT_SETTINGS.tasksBoard);
  });

  it("shows the team of the task it is on, and offers that team's people", () => {
    focus = on("task-3");
    const { feed, send, render } = mounted();
    act(() => feed.opened());
    // Life 2 at 14: task-3 was handed to web.
    send(shownAt(2, 14));
    render();
    expect(dialog().listKey).toBe("team-2");
    focus = null;
    render();
    expect(dialog().listKey).toBe("team-1");
    expect(JSON.stringify(dialog().form)).toContain("impl-2");
  });

  it("opens a row clicked and puts it away clicked again; Escape peels the panel, then closes the dialog", () => {
    const { feed, send, onClose } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().select("task-1"));
    expect(focus).toEqual(on("task-1"));
    act(() => dialog().select("task-1"));
    expect(focus).toBeNull();
    act(() => dialog().select("task-1"));
    act(() => dialog().escape());
    expect(onClose).not.toHaveBeenCalled();
    expect(focus).toBeNull();
    act(() => dialog().escape());
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("offers a database that cannot be used its newest backup, asks the store for it each time, and restores it once confirmed", async () => {
    let backups = [5_000, 1_000];
    let stands: "damaged" | "missing" = "damaged";
    const status = vi.fn(() =>
      Promise.resolve<StoreStatus>(stands === "damaged" ? { kind: stands, error: { code: "corrupt", detail: "bad page" }, backups } : { kind: stands, left: { kind: "setAside" }, backups }),
    );
    const restoreBackup = vi.fn(() => Promise.resolve());
    const { feed, send } = mounted(undefined, { status, restoreBackup });
    // Before the boards are open, the store is not read: nothing is offered.
    send({ kind: "store", store: { kind: "damaged" } });
    await settle();
    expect(status).not.toHaveBeenCalled();
    act(() => feed.opened());
    await settle();
    expect(dialog().restore).toEqual(restoreView({ kind: "damaged", backups }, 1_000));
    expect(dialog().restoreConfirm).toBeNull();
    act(() => dialog().askRestore());
    expect(dialog().restoreConfirm).toEqual(dialog().restore);
    act(() => dialog().confirmRestore());
    await settle();
    expect(restoreBackup).toHaveBeenCalledWith(5_000);
    // Usable again, it offers nothing; found missing, it asks anew.
    send({ kind: "store", store: { kind: "ready" } });
    expect(dialog().restore).toBeNull();
    backups = [];
    stands = "missing";
    send({ kind: "store", store: { kind: "missing" } });
    await settle();
    expect(status).toHaveBeenCalledTimes(2);
    expect(dialog().restore).toEqual(restoreView({ kind: "missing", backups: [] }, 1_000));
  });

  it("starts an empty database where there is no backup, and says a refused one in the store's words", async () => {
    const startEmpty = vi.fn(() => Promise.reject({ code: "busy" }));
    const { feed, send } = mounted(undefined, { status: () => Promise.resolve({ kind: "missing", left: { kind: "setAside" }, backups: [] }), startEmpty });
    act(() => feed.opened());
    send({ kind: "store", store: { kind: "missing" } });
    await settle();
    act(() => dialog().askRestore());
    act(() => dialog().confirmRestore());
    await settle();
    expect(startEmpty).toHaveBeenCalledTimes(1);
    expect(dialog().refusal).toEqual({ act: "restore", taskId: null, field: null, why: { kind: "store", error: { code: "busy" } } });
  });

  it("offers nothing for a database a newer build wrote: the store's answer says no restore is taken", async () => {
    const status = vi.fn(() => Promise.resolve<StoreStatus>({ kind: "tooNew", migration: "9" }));
    const { feed, send } = mounted(undefined, { status });
    act(() => feed.opened());
    send({ kind: "store", store: { kind: "pending" } });
    await settle();
    // Not said yet: nothing to ask.
    expect(status).not.toHaveBeenCalled();
    send({ kind: "store", store: { kind: "too-new" } });
    await settle();
    expect(status).toHaveBeenCalledTimes(1);
    expect(dialog().restore).toBeNull();
  });

  it("offers a second damage nothing of the first's answer until the store answers again", async () => {
    const answers: ((status: StoreStatus) => void)[] = [];
    const status = vi.fn(() => new Promise<StoreStatus>((resolve) => answers.push(resolve)));
    const { feed, send } = mounted(undefined, { status });
    act(() => feed.opened());
    send({ kind: "store", store: { kind: "damaged" } });
    await settle();
    await act(async () => answers[0]?.({ kind: "damaged", error: { code: "corrupt", detail: "bad page" }, backups: [111] }));
    expect(dialog().restore).toEqual(restoreView({ kind: "damaged", backups: [111] }, 1_000));
    send({ kind: "store", store: { kind: "ready" } });
    send({ kind: "store", store: { kind: "damaged" } });
    await settle();
    // Damaged again: the first damage's backup is not offered for this one.
    expect(dialog().restore).toBeNull();
    await act(async () => answers[1]?.({ kind: "damaged", error: { code: "corrupt", detail: "bad page" }, backups: [222] }));
    expect(dialog().restore).toEqual(restoreView({ kind: "damaged", backups: [222] }, 1_000));
  });

  it("says in the open task's panel why the board would not be read for it", async () => {
    const refusal = { kind: "read", refusal: { kind: "unknown-task", id: "task-1" } } as const;
    const { feed, send } = mounted(undefined, { task: () => Promise.reject(refusal) });
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().select("task-1"));
    await settle();
    expect(dialog().detail?.readRefusal).toBe(notReadWords(refusal, PERSON));
  });

  it("hands the form the board's measure of what is typed", async () => {
    const measure = vi.fn(() => Promise.resolve({ kept: 3, cap: 120, problem: null }));
    mounted(undefined, { measure });
    await dialog().measure("title", "abc");
    expect(measure).toHaveBeenCalledWith("title", "abc");
  });

  it("says an intent whose door threw as one that may have been done, and logs why", async () => {
    const { feed, send, warn } = mounted(() => Promise.reject(new Error("the bridge is gone")));
    act(() => feed.opened());
    send(shownAt(1, 9));
    await act(async () => {
      await dialog().comment("task-1", "hi");
    });
    expect(dialog().refusal?.why).toEqual({ kind: "unanswered" });
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the bridge is gone"));
  });

  it("says the person's own change withdrawn after it was taken where a refused one is said, and no agent's", () => {
    const { feed, send } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().select("task-1"));
    const asked = { kind: "move", to: "done" } as const;
    const refusal = { kind: "unknown-task", id: "task-1" } as const;
    const taken = { id: 1, rev: 2, tasks: ["task-1"], asked, refusal };
    send({ kind: "withdrawn", project: PROJECT, life: 1, notices: [{ ...taken, by: { kind: "role", address: "impl-1" } }] });
    expect(dialog().refusal).toBeNull();
    send({ kind: "withdrawn", project: "ws-2", life: 1, notices: [{ ...taken, by: { kind: "person" } }] });
    expect(dialog().refusal).toBeNull();
    send({ kind: "withdrawn", project: PROJECT, life: 1, notices: [{ ...taken, by: { kind: "person" } }] });
    expect(dialog().refusal).toEqual({ act: "task", taskId: "task-1", field: "status", why: { kind: "withdrawn", asked, refusal } });
    // It goes with the place it was read at, as any refusal does.
    act(() => dialog().select("task-2"));
    expect(dialog().refusal).toBeNull();
  });

  it("tells whoever runs the board: the number typed, then their pane — and not taken there, the card stays and says so", async () => {
    const { feed, send, panes, warn } = mounted();
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().select("task-1"));
    const tell = () => act(async () => dialog().tell("task-1", "lead", "pane-1"));
    panes.typeInto.mockResolvedValueOnce("noTerminal");
    await tell();
    expect(panes.goTo).not.toHaveBeenCalled();
    expect(dialog().refusal).toEqual({ act: "task", taskId: "task-1", field: null, why: { kind: "not-typed", to: "lead" } });
    panes.typeInto.mockRejectedValueOnce(new Error("the bridge is gone"));
    await tell();
    expect(panes.goTo).not.toHaveBeenCalled();
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the bridge is gone"));
    await tell();
    expect(panes.typeInto).toHaveBeenLastCalledWith("pane-1", "task-1 ");
    expect(panes.goTo).toHaveBeenCalledExactlyOnceWith(PROJECT, "pane-1");
    expect(dialog().refusal).toBeNull();
  });

  it("a task made is seen in the list: the label and the text that hide it go", async () => {
    const asked: string[] = [];
    const search: BoardDoors["search"] = async (_project, text) => {
      asked.push(text);
      return { life: 1, version: 9, rev: null, answer: { hits: [], more: false } };
    };
    const { feed, send } = mounted(async () => applied("task-10"), { search });
    act(() => feed.opened());
    send(shownAt(1, 9));
    act(() => dialog().filterBy({ label: "nowhere" }));
    act(() => void dialog().search("brief"));
    act(() => dialog().compose());
    act(() => dialog().changeDraft((now) => ({ ...now, title: "Ship it" })));
    act(() => dialog().create());
    await settle();
    expect(asked).toContain("brief");
    expect(dialog().searchText).toBe("");
    expect(dialog().filters.chips).toEqual([]);
  });

  describe("the place left for an agent's pane", () => {
    /** The board at 1@9, left from task-1 wide with a search typed. */
    function left() {
      const rig = mounted();
      act(() => rig.feed.opened());
      rig.send(shownAt(1, 9));
      act(() => void dialog().search("brief"));
      act(() => dialog().select("task-1"));
      act(() => dialog().toggleWide());
      act(() => dialog().goToPane("pane-2"));
      expect(rig.panes.goTo).toHaveBeenCalledExactlyOnceWith(PROJECT, "pane-2");
      return rig;
    }
    const place = () => [dialog().listKey, dialog().openId, dialog().wide, dialog().searchText];
    const CLEAN = ["team-1", null, false, ""];

    it("comes back at the plain door: the task, wide as it was, over the search as it was typed — once", async () => {
      const { reopened } = left();
      reopened();
      expect(place()).toEqual(["team-1", "task-1", true, "brief"]);
      reopened();
      expect(place()).toEqual(CLEAN);
      await settle();
    });

    it("is not gone back to at a door that names a task or a team, nor on another team — and is not kept for later", async () => {
      for (const [door, expected] of [
        [{ focus: on("task-2") }, ["team-1", "task-2", false, ""]],
        [{ focus: expanded("task-2") }, ["team-1", "task-2", true, ""]],
        [{ target: { projectId: PROJECT, teamId: "team-1" } }, CLEAN],
        [{ stageTeam: "team-2" }, ["team-2", null, false, ""]],
      ] as const) {
        const { reopened } = left();
        reopened(door);
        expect(place()).toEqual(expected);
        reopened({ stageTeam: "team-1" });
        expect(place()).toEqual(CLEAN);
        act(() => root.unmount());
        root = createRoot(host);
        focus = null;
      }
      await settle();
    });
  });

  describe("over all teams", () => {
    /** Life 4 at 27, every team's tasks listed: task-1 is api's, task-6
     * web's. */
    function everyTeam(...args: Parameters<typeof mounted>) {
      const rig = mounted(...args);
      act(() => rig.feed.opened());
      rig.send(shownAt(4, 27));
      act(() => dialog().selectTeam("all"));
      return rig;
    }
    const project = () => teamedProjects()[0];
    const listed = () => dialog().listItems.flatMap((item) => (item.kind === "row" ? [item.key] : []));

    it("lists every team's tasks, and stays there over a task a door leads to", async () => {
      const { render } = everyTeam();
      expect([dialog().listKey, listed().includes("task-1"), listed().includes("task-6")]).toEqual(["all", true, true]);
      focus = on("task-6");
      render();
      expect([dialog().listKey, dialog().openId]).toEqual(["all", "task-6"]);
      expect(dialog().detail?.meta).toMatch(/^web · by /);
      await settle();
    });

    it("asks every act for the task's own team, with that team's roster", async () => {
      const { intents } = everyTeam();
      const rosters = [teamRoster(project(), "team-1"), teamRoster(project(), "team-2")];
      expect(rosters[0]).not.toEqual(rosters[1]);
      await act(async () => void (await dialog().comment("task-1", "hi")));
      await act(async () => void (await dialog().comment("task-6", "hi")));
      expect(intents.map(({ roster }) => roster)).toEqual(rosters);
      await settle();
    });

    it("finds a row's agent on the row's own team", async () => {
      everyTeam();
      for (const team of ["team-1", "team-2"]) {
        const member = present(project().panes.find((pane) => pane.team.teamId === team), `a member of ${team}`);
        expect(dialog().rowAgentAt(member.team.role, team).pane).toEqual({ kind: "pane", paneId: member.id });
      }
      await settle();
    });

    it("asks on which team a new task goes, and makes it there, for its roles", async () => {
      const { intents } = everyTeam();
      act(() => dialog().toggleCompose());
      expect(dialog().composing).toBe(false);
      expect(dialog().newTaskTeamPick?.sections[0]?.items.map((row) => row.value)).toEqual(["team-1", "none", "team-2", "team-r"]);
      act(() => dialog().pickNewTaskTeam("team-2"));
      expect([dialog().composing, dialog().newTaskTeamPick, dialog().form?.title]).toEqual([true, null, "New task · web"]);
      act(() => dialog().changeDraft((now) => ({ ...now, title: "Ship it" })));
      act(() => dialog().create());
      await settle();
      expect(intents[0]).toMatchObject({ roster: teamRoster(project(), "team-2"), op: { kind: "create", task: { teamId: "team-2" } } });
      expect(dialog().listKey).toBe("all");
    });

    it("puts a task begun under the open one on that one's team, unasked", async () => {
      everyTeam();
      act(() => dialog().select("task-1"));
      act(() => dialog().pickInSpotlight({ kind: "compose", parent: "task-1", title: "", back: { text: "", row: "new-under" } }));
      expect([dialog().composing, dialog().form?.title]).toEqual([true, "New task · api"]);
      await settle();
    });

    it("keeps the project filter with only one team left", async () => {
      const { disband } = everyTeam();
      disband("team-2");
      expect([dialog().listKey, listed().includes("task-1"), listed().includes("task-6")]).toEqual(["all", true, true]);
      disband("team-r");
      expect([dialog().listKey, dialog().teams.length]).toEqual(["all", 1]);
      await settle();
    });

    it("folds its own groups, and is gone back to from an agent's pane of the task's team", async () => {
      const { onGroups, reopened } = everyTeam();
      act(() => dialog().fold("todo"));
      expect(onGroups.mock.calls[0]?.[0]).toBe("all");
      act(() => dialog().select("task-6"));
      act(() => dialog().goToPane("pane-2"));
      reopened({ stageTeam: "team-2" });
      expect([dialog().listKey, dialog().openId]).toEqual(["all", "task-6"]);
      reopened({ stageTeam: "team-2" });
      expect([dialog().listKey, dialog().openId]).toEqual(["team-2", null]);
      // With no team on the stage it starts on the list shown last, and is
      // gone back to there as well.
      act(() => dialog().selectTeam("all"));
      act(() => dialog().select("task-6"));
      act(() => dialog().goToPane("pane-2"));
      reopened();
      expect([dialog().listKey, dialog().openId]).toEqual(["all", "task-6"]);
      await settle();
    });
  });
});
