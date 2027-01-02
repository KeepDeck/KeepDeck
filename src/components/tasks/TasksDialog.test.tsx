// @vitest-environment happy-dom
import { StrictMode, act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { SEARCH_DELAY_MS, appliedAs, boardNavigation, boardRig, createAgentStatusTracker, exampleDetails, tasksEnableStatus, teamedProjects } from "../../app/testing";
import { details, heard } from "../../ipc/generated/tasks/feedExamples";
import type { SessionMention } from "../../ipc/history";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { HandIn } from "../../ipc/generated/tasks/HandIn";
import type { LogChange } from "../../ipc/generated/tasks/LogChange";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { Pick as PickerAsk } from "../../ipc/generated/tasks/Pick";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Match } from "../../ipc/generated/tasks/Match";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { TasksDialog } from "./TasksDialog";
import { TASK_REFS } from "./TaskText";
import { LAST_LIFE, heldAt, publishedFacts, shownAt } from "../../presentation/tasks/published.test-support";
import { addLabel, removeBlocker, removeLabel } from "../../presentation/tasks/changes";
import { NO_QUERY } from "../../presentation/tasks/queryView";
import { PERSON, notAppliedWords, refusalWords } from "../../presentation/tasks/refusalWords";
import { DIALOG_WORDS, FIELD_WORDS, LADDER_WORDS, NEW_TASK_LABEL, POOL_LABEL, focusAfter, type BoardTarget, type TaskFocus } from "../../presentation/tasks";
import type { TasksBy, Project } from "../../domain/deck";
import type { SessionRecord } from "../../domain/journal";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import type { ArtifactsRegistryReadPort } from "../../app/artifacts/registryRead";
import { createDragManager, DragManagerProvider } from "../../ui/dragManager";
import { pointerEvent } from "../../ui/dragManager.test-support";

// The dialog over the boards as the page holds them: a feed shown what the
// boards' machines published (`feedExamples.ts`), the doors doubled at the
// IPC edge. What a board allows and refuses is in the views the machines
// published; what the dialog does with them — shows, opens, asks — is
// what is pinned here. A case whose board the examples do not hold, and
// only the machine can give, is in TasksDialog.host.test.tsx.

// The registry's reads are a port the dialog is handed; the open-by-identity
// ladder is doubled at its IPC edge so a click on an attachment is observed.
const openArtifact = vi.hoisted(() => vi.fn(async (_projectId: string, _ref: string | null) => "http://x"));
vi.mock("../../app/artifacts/useArtifactOpener", () => ({ useArtifactOpener: () => openArtifact }));
import { present } from "@keepdeck/plugin-api/testing";

const writeText = vi.hoisted(() => vi.fn(async (_text: string) => {}));
vi.mock("../../ipc/clipboard", () => ({ writeText }));
/** The sessions the index finds the open task named in. */
const mentioned = vi.hoisted((): { now: SessionMention[] } => ({ now: [] }));
vi.mock("../../ipc/history", async (original) => ({ ...(await original<typeof import("../../ipc/history")>()), indexMentions: async () => mentioned.now }));
const machine = vi.hoisted(() => ({ down: null as string | null }));
vi.mock("../../app/useAgentLifecycle", () => ({
  useAgentLifecycle: (pane: string | null) => (pane === null ? null : pane === machine.down ? { kind: "exited" } : { kind: "running" }),
}));

/** What the project published, or a store that refuses or never answers. */
const registry: { rows: { id: string; title: string }[] | "refuses" | "silent" } = { rows: [] };
const artifactReads: ArtifactsRegistryReadPort = {
  list: async () => {
    if (registry.rows === "silent") return new Promise(() => {});
    if (registry.rows === "refuses") throw new Error("the store is another process's");
    return registry.rows.map((row) => ({ ...row, versionCount: 1, updatedAt: 0, generation: "g" }));
  },
  versions: async () => [],
};

/** The browser the dialog's links go to. */
const onOpenUrl = vi.fn();

// The settings owner as a live in-memory store.
const settingsStore = vi.hoisted(() => ({ current: null as Settings | null }));
vi.mock("../../app/useSettings", async () => (await import("../../app/testing")).settingsHooksOver(settingsStore));

/** What is folded as the deck keeps it — the project's view's — here
 * plain values the dialog's writes replace. */
const deckView = { tasksBy: "status" as TasksBy, foldedEpics: [] as readonly string[], foldedGroups: {} as Readonly<Record<string, readonly string[]>>, recentTasks: [] as readonly string[] };
const recentTasks = (rerender: () => void) => ({
  uids: deckView.recentTasks,
  onChange: (uids: readonly string[]) => {
    deckView.recentTasks = uids;
    rerender();
  },
});
const boardFolds = (rerender: () => void) => ({
  by: deckView.tasksBy,
  onBy: (by: TasksBy) => {
    deckView.tasksBy = by;
    rerender();
  },
  epics: deckView.foldedEpics,
  onEpics: (uids: readonly string[]) => {
    deckView.foldedEpics = uids;
    rerender();
  },
  groups: deckView.foldedGroups,
  onGroups: (teamId: string, groups: readonly string[]) => {
    deckView.foldedGroups = { ...deckView.foldedGroups, [teamId]: groups };
    rerender();
  },
});

const flush = () => act(async () => {});

let host: HTMLDivElement;
let root: Root;
let focus: TaskFocus | null;
/** Task `taskId` of the project the dialog is shown first. */
const on = (taskId: string): TaskFocus => ({ projectId: "ws-1", taskId });
/** The team the stage has open, as App hands it to the dialog. */
let stageTeam: string | null;
/** The team whose board a card's line opened. */
let target: BoardTarget | null = null;
/** The project a notification took the person from, as App names it. */
let backTo: string | null = null;
const onBack = vi.fn();
const panes = { goTo: vi.fn(), typeInto: vi.fn(async () => "taken" as const) };
/** The project's recorded sessions, and what a transcript reads. */
let records: SessionRecord[] = [];
const transcript = vi.fn(async () => ({ entries: [{ role: "user" as const, text: "Take task-2" }] }));
const sessionIndex = { revision: 1, ensureFresh: () => {}, transcript };
/** No question of the app stands over the dialog. */
let canClose = true;
/** What the agents say of themselves: nothing, until a case has one speak. */
let statusTracker = createAgentStatusTracker();

/** The list and the open task's card are windowed lists: happy-dom lays
 * nothing out, so the browser's geometry is imitated — the list 600px tall
 * and 900 wide, a row 34; the open card tall enough to draw every row. */
let restoreViewport: () => void;
let restoreCard: () => void;

beforeEach(() => {
  settingsStore.current = DEFAULT_SETTINGS;
  target = null;
  backTo = null;
  onBack.mockClear();
  panes.goTo.mockClear();
  canClose = true;
  statusTracker = createAgentStatusTracker();
  deckView.tasksBy = "status";
  deckView.foldedEpics = [];
  deckView.foldedGroups = {};
  registry.rows = [];
  records = [];
  mentioned.now = [];
  transcript.mockClear();
  onOpenUrl.mockClear();
  installResizeObserver();
  restoreViewport = pinListViewport("tasks__list", 600, 900, 34);
  restoreCard = pinListViewport("tasks__detail-body", 4000, 440, 40);
  document.body.innerHTML = "";
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  focus = null;
  stageTeam = "team-1";
});
afterEach(() => {
  act(() => root.unmount());
  restoreCard();
  restoreViewport();
});

const text = () => document.body.textContent ?? "";
const buttons = () => Array.from(document.querySelectorAll<HTMLButtonElement>("button"));
const button = (label: string) => {
  // By its words, or — an icon button — by its accessible name.
  const found = buttons().find((b) => b.textContent?.trim() === label || (b.textContent?.trim() === "" && b.getAttribute("aria-label") === label));
  if (!found) throw new Error(`no button "${label}" among ${buttons().map((b) => b.textContent).join(" | ")}`);
  return found;
};
const teamPicked = () => pickerNamed("Team")?.querySelector(".dropdown__label")?.textContent;
/** Each shown row's own control — what a click opens. */
const rowOpens = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__row .tasks__row-open"));
const rowTitles = () => Array.from(document.querySelectorAll(".tasks__list .tasks__row-title")).map((t) => t.textContent);
const rowOpen = (title: string) => present(rowOpens().find((c) => c.querySelector(".tasks__row-title")?.textContent === title), `task row "${title}"`);
/** A status group's heading in the list, by its words. */
const groupHeading = (label: string) =>
  present(Array.from(document.querySelectorAll<HTMLElement>(".tasks__list-item .tasks__group")).find(
    (h) => h.querySelector(".tasks__group-label")?.textContent === label,
  ), "task group matching label");
const pointerAt = (type: string, target: EventTarget, x: number, y: number) =>
  target.dispatchEvent(pointerEvent(type, { clientX: x, clientY: y }));
const menuOf = (id: string) => present(document.querySelector<HTMLButtonElement>(`aside[aria-label="Task ${id}"] button[aria-label="More for ${id}"]`), `${id}'s menu`);
const menuItem = (label: string) =>
  present(Array.from(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')).find((b) => b.textContent?.includes(label)), `menu item "${label}"`);
/** The + of the open card's links pressed, and its window on links of `kind`. */
const linksAs = async (kind: "Subtask" | "Blocker" | "Parent") => {
  await press("Add a link");
  await press(kind);
};
const paletteField = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette's field");
const paletteEnter = async () => {
  act(() => void paletteField().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
  await flush();
};
/** The rows of the palette, each with what stands beside it. */
const paletteRows = () => [...document.querySelectorAll(".palette__item")].map((row) => row.querySelector(".palette__name")?.textContent);
const freshRows = () => [...document.querySelectorAll(".tasks__link-row--fresh .tasks__row-title")].map((title) => title.textContent);
/** A rig whose board offers each pick the tasks of `offered` by its kind; the
 * rest is answered from the examples, or by `doors`. */
function offeringRig(offered: Partial<Record<PickerAsk["kind"], string[]>>, doors: Parameters<typeof boardRig>[0] = {}) {
  const rig: ReturnType<typeof boardRig> = boardRig({
    task: (project, id, read) => {
      if (read.kind !== "candidates") return exampleDetails(rig.feed, project, id);
      const { life, version } = present(rig.feed.view(project), "the board shown");
      return Promise.resolve({ life, version, rev: null, answer: { kind: "candidates", candidates: { offered: offered[read.pick.kind] ?? [], refused: [] } } });
    },
    ...doors,
  });
  return rig;
}
/** Type into a field as a person does: through the prototype's setter, as
 * React's value tracker records a direct `.value` write as already known. */
function typeInto(field: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  act(() => {
    present(present(Object.getOwnPropertyDescriptor(proto, "value"), "value property descriptor").set, "value setter").call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const escapeOn = (target: EventTarget = document.body) =>
  act(() => void target.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })));

/** A palette row by its words. */
function paletteOption(label: string): HTMLButtonElement {
  return present(Array.from(document.querySelectorAll<HTMLButtonElement>(".palette__item")).find(
    (row) => row.querySelector(".palette__name")?.textContent === label,
  ), "palette item matching label");
}

/** The view of task `id` on the board shown at `(life, version)`. */
function viewAt(life: number, version: number, id: string): TaskView {
  return present(heldAt(life, version).snapshot.tasks.find((task) => task.head.id === id), `${id} at ${life}@${version}`);
}

/** The Board shown at `(life, version)`, its tasks as `edit` makes them. */
function shownWith(life: number, version: number, edit: (tasks: TaskView[]) => TaskView[]): Published {
  const shown = shownAt(life, version);
  if (shown.kind !== "board" || shown.stage.kind !== "ready") throw new Error(`a ready board at ${life}@${version}`);
  return { ...shown, stage: { ...shown.stage, board: { ...shown.stage.board, tasks: edit(shown.stage.board.tasks) } } };
}

/** The uid the task `id` has on the board shown at `(1, 9)`. */
function uidOf(id: string): string {
  let uid: string | undefined;
  shownWith(1, 9, (tasks) => {
    uid = tasks.find((task) => task.head.id === id)?.head.uid;
    return tasks;
  });
  return present(uid, id);
}

/** The Delta of `life` from `from`, as it was heard. */
function heardDelta(life: number, from: number): Published {
  return present(heard.find((message) => message.kind === "delta" && message.life === life && message.from === from), `a Delta of ${life} from ${from}`);
}

/** The dialog over `rig`'s boards, shown `project`; returns its render,
 * which takes the next project. The boards are on. */
function mount(rig: ReturnType<typeof boardRig>, initial: Project | null = teamedProjects()[0], strict = false, onClose = vi.fn()) {
  let project = initial;
  // The page's one drag manager, as the app's root hands it.
  const drags = createDragManager();
  const render = (next?: Project) => {
    if (next) project = next;
    const dialog = createElement(TasksDialog, {
      navigation: boardNavigation(project),
      tasks: rig.access,
      artifactReads,
      onOpenUrl,
      project,
      stageTeam,
      target,
      focus,
      // As the modal router keeps it.
      onFocus: (projectId: string, taskId: string | null) => {
        focus = focusAfter(focus, projectId, taskId);
        render();
      },
      onClose,
      canClose,
      backTo,
      onBack,
      panes,
      boardFolds: boardFolds(() => void render()),
      recentTasks: recentTasks(() => void render()),
      sessions: { records, index: sessionIndex },
      agents: [],
    });
    const page = createElement(AppRuntimeProvider, { runtime: { statusTracker } }, createElement(DragManagerProvider, { manager: drags }, dialog));
    return act(() => root.render(strict ? createElement(StrictMode, null, page) : page));
  };
  return render;
}

/** A rig shown `message` with the dialog mounted over it. */
async function shown(message: Published, rig = boardRig(), project: Project | null = teamedProjects()[0], strict = false, onClose = vi.fn()) {
  const render = mount(rig, project, strict, onClose);
  render();
  act(() => rig.feed.opened());
  act(() => rig.publish(message));
  await flush();
  await flush();
  return { rig, render, publish: (next: Published) => act(() => rig.publish(next)) };
}

/** Presses the button named so and waits its fold out: the rows it opens are
 * drawn as it runs. */
const press = async (name: string) => {
  act(() => button(name).click());
  await flush();
};

/** The last of what was asked. */
const lastOf = <T,>(asked: readonly T[]): T | undefined => asked[asked.length - 1];

/** A held intent: its answer comes when the test releases it. */
function heldIntent(answer: Asked) {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { intent: () => gate.then(() => answer), release };
}

/** What the open panel says was refused, if anything. */
const panelAlert = () => document.querySelector(".tasks__detail [role=\"alert\"]")?.textContent;

describe("TasksDialog", () => {
  it("offers a damaged database's restore, and restores only once the person confirms", async () => {
    const takenAt = Date.now();
    const restoreBackup = vi.fn(() => Promise.resolve());
    const rig = boardRig({ status: () => Promise.resolve({ kind: "damaged", error: { code: "corrupt", detail: "bad page" }, backups: [takenAt] }), restoreBackup });
    await shown({ kind: "store", store: { kind: "damaged" } }, rig);
    const offer = Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__restore button"))[0];
    expect(offer.textContent).toBe("Restore the backup from now");
    act(() => offer.click());
    await flush();
    // Asked first: nothing restored yet.
    expect(restoreBackup).not.toHaveBeenCalled();
    expect(document.querySelector(".confirm__title")?.textContent).toBe("Restore the task database?");
    const yes = present(Array.from(document.querySelectorAll<HTMLButtonElement>(".confirm__actions button")).find((b) => b.textContent === "Restore"), "button \"Restore\"");
    act(() => yes.click());
    await flush();
    expect(restoreBackup).toHaveBeenCalledWith(takenAt);
  });

  it("shows the board as a list, opens a task on click, and moves it with the status picker", async () => {
    const { rig, publish } = await shown(shownAt(1, 9));
    expect(text()).toContain("To do");
    expect(rowTitles()).toEqual(["Write the whole brief", "Review the brief"]);
    expect(document.querySelector('[role="radio"][aria-checked="true"]')?.textContent).toBe("By status");

    act(() => rowOpens()[0].click());
    await flush();
    expect(focus).toEqual(on("task-1"));
    expect(text()).toContain("by you");

    // The board in a later life, where task-1 is moved: a newer life takes
    // the view's place, and the move is asked and lands on that board.
    publish(shownAt(3, 5));
    await flush();
    // The status picker offers the person every status, in board order —
    // the moves the board published for the task, and where it stands.
    const statusPicker = () => present(pickerNamed("Status"), "the status picker");
    const options = () => Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]'));
    const EVERY = ["Blocked", "Backlog", "To do", "In progress", "Review", "Done", "Cancelled"];
    act(() => statusPicker().click());
    await flush();
    expect(options().map((o) => o.textContent)).toEqual(EVERY);
    act(() => present(options().find((o) => o.textContent === "In progress"), "option \"In progress\"").click());
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "status", to: "in-progress" }] }]);
    publish(heardDelta(3, 5));
    await flush();
    // Landed: the picker stands on the new status, and offers every one still.
    expect(statusPicker().textContent).toContain("In progress");
    act(() => statusPicker().click());
    await flush();
    expect(options().map((o) => o.textContent)).toEqual(EVERY);
  });

  it("narrows to a label clicked on a row — its chip clears it; there is no Blocked filter", async () => {
    await shown(shownAt(1, 11));
    const chip = () => document.querySelector<HTMLButtonElement>('button[aria-label="label: docs, show every label"]');
    expect(buttons().some((b) => b.textContent?.trim() === "Blocked")).toBe(false);
    expect(chip()).toBeNull();
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__row .kd-tag:not(.kd-tag--outline)"), "a row's label").click());
    await flush();
    expect(rowTitles()).toEqual(["Write the whole brief"]);
    expect(chip()?.textContent).toBe("label: docs ✕");
    act(() => present(chip(), "label filter chip").click());
    await flush();
    expect(rowTitles()).toEqual(["Write the whole brief", "Review the brief"]);
    expect(chip()).toBeNull();
  });

  it("folds a group, opens a task from a row, and walks with J / K", async () => {
    const { render } = await shown(shownAt(1, 9));
    const rows = () => Array.from(document.querySelectorAll<HTMLElement>(".tasks__row"));
    const open = (row: HTMLElement) => present(row.querySelector<HTMLButtonElement>(".tasks__row-open"), "a row's open control");
    act(() => groupHeading("To do").click());
    await flush();
    expect(rows()).toEqual([]);
    act(() => groupHeading("To do").click());
    await flush();
    expect(rowTitles()).toEqual(["Write the whole brief", "Review the brief"]);

    // A row opens its task over the list; the list stays where it is.
    act(() => open(rows()[0]).click());
    await flush();
    render();
    await flush();
    expect(focus).toEqual(on("task-1"));
    expect(open(rows()[0]).getAttribute("aria-pressed")).toBe("true");
    // J walks to the next task, the card following; not while typing.
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyJ", key: "j" })));
    await flush();
    render();
    await flush();
    expect(focus).toEqual(on("task-2"));
    const composer = present(document.querySelector<HTMLTextAreaElement>("textarea"), "the comment field");
    act(() => void composer.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyK", key: "k", bubbles: true })));
    await flush();
    expect(focus).toEqual(on("task-2"));
  });

  it("keeps the open task's row under its folded group, and the walk goes on from it", async () => {
    await shown(shownAt(4, 27));
    act(() => rowOpen(viewAt(4, 27, "task-2").head.title).click());
    await flush();
    act(() => groupHeading("To do").click());
    await flush();
    const row = present(document.querySelector<HTMLElement>('.tasks__row-open[data-item-focus="task-2"]'), "the open row").closest(".tasks__row");
    expect(row?.querySelector(".tasks__row-now")?.textContent).toBe("open now");
    // Up from where it stands, not from an end of the list.
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyK", key: "k" })));
    await flush();
    expect(focus).toEqual(on("task-4"));
    // Open no more, it is folded with its group.
    expect(document.querySelector('[data-item-focus="task-2"]')).toBeNull();
  });

  describe("closing a card whose task left its place in the list", () => {
    /** Ten more in To do, every other one labelled "ui". */
    const board = (version: number, moved?: TaskView["head"]["status"], ...which: number[]) =>
      shownWith(1, version, (tasks) => {
        const [one] = tasks;
        const more = Array.from({ length: 10 }, (_, n) => ({ ...one, head: { ...one.head, id: `task-${20 + n}`, uid: `uid-${20 + n}`, title: `Part ${n}`, labels: n % 2 === 0 ? [] : ["ui"], ...(which.includes(n) && moved && { status: moved }) } }));
        return [...tasks, ...more];
      });
    const keys = () => Array.from(document.querySelectorAll<HTMLElement>(".tasks__row-open")).map((row) => present(row.dataset.itemFocus, "its key"));
    const close = async () => {
      escapeOn(present(document.activeElement, "the focus"));
      await flush();
      await flush();
      return document.activeElement instanceof HTMLElement ? document.activeElement.dataset.itemFocus : undefined;
    };

    it("puts the keyboard on the row next to where it was, not to where it was drawn as the open one", async () => {
      const { publish } = await shown(board(9));
      act(() => rowOpen("Part 4").click());
      await flush();
      const before = keys();
      publish(board(11, "cancelled", 4));
      await flush();
      expect(document.querySelector('[data-item-focus="task-24"] .tasks__row-now')).not.toBeNull();
      expect(await close()).toBe(before[before.indexOf("task-24") + 1]);
    });

    it.each([
      { by: "By status", filtered: true, to: "cancelled" },
      { by: "By status", filtered: false, to: "in-progress" },
      { by: "By parent", filtered: true, to: "cancelled" },
      { by: "By parent", filtered: false, to: "in-progress" },
    ] as const)("the same when its row went elsewhere in the list: $by, filtered $filtered, to $to; put away by that row, the row has it", async ({ by, filtered, to }) => {
      const { publish } = await shown(board(9));
      await press(by);
      if (filtered) act(() => present(document.querySelector<HTMLElement>(".tasks__row-label"), "a label").click());
      await flush();
      act(() => rowOpen("Part 5").click());
      await flush();
      const before = keys();
      publish(board(11, to, 5));
      await flush();
      expect(document.querySelector('[data-item-focus="task-25"] .tasks__row-now')).toBeNull();
      expect(keys().indexOf("task-25")).not.toBe(before.indexOf("task-25"));
      expect(await close()).toBe(before[before.indexOf("task-25") + 1]);
      for (let press = 0; press < 2; press++) {
        act(() => rowOpen("Part 5").click());
        await flush();
      }
      await flush();
      expect([focus, document.activeElement instanceof HTMLElement && document.activeElement.dataset.itemFocus]).toEqual([null, "task-25"]);
    });

    it.each(["another task and Back", "the new task's form and Escape"])("keeps the old place through %s", async (visit) => {
      const { publish } = await shown(board(9));
      act(() => rowOpen("Part 5").click());
      await flush();
      const next = keys()[keys().indexOf("task-25") + 1];
      publish(board(11, "in-progress", 5));
      await flush();
      const list = present(document.querySelector<HTMLElement>(".tasks__list"), "the list");
      const scrolls = vi.spyOn(list, "scrollTo");
      if (visit === "another task and Back") {
        act(() => rowOpen("Part 9").click());
        await flush();
        expect(focus).toEqual(on("task-29"));
        await walk("Back");
      } else {
        await press(NEW_TASK_LABEL);
        await flush();
        scrolls.mockClear();
        escapeOn(present(document.activeElement, "the focus"));
        await flush();
        await flush();
        // The list stands where it was left.
        expect(scrolls).not.toHaveBeenCalled();
      }
      expect(focus).toEqual(on("task-25"));
      expect(await close()).toBe(next);
      // Closed, that is over: opened again, its place is where it stands.
      act(() => rowOpen("Part 5").click());
      await flush();
      expect(await close()).toBe("task-25");
    });

    it("is on the row of the task walked to since, where the walk found it", async () => {
      const { publish } = await shown(board(9));
      act(() => rowOpen("Part 5").click());
      await flush();
      // The one below left with it, and is walked to there.
      const below = keys()[keys().indexOf("task-25") + 1];
      publish(board(11, "in-progress", 5, Number(below.slice("task-".length)) - 20));
      await flush();
      const down = keys().indexOf(below) > keys().indexOf("task-25");
      act(() => void window.dispatchEvent(new KeyboardEvent("keydown", down ? { code: "KeyJ", key: "j" } : { code: "KeyK", key: "k" })));
      await flush();
      expect(focus).toEqual(on(below));
      expect(await close()).toBe(below);
    });

    it("is on the task's own row in a view chosen since", async () => {
      const { publish } = await shown(board(9));
      act(() => rowOpen("Part 5").click());
      await flush();
      publish(board(11, "in-progress", 5));
      await flush();
      await press("By parent");
      await flush();
      expect(await close()).toBe("task-25");
    });

    it("the same when a filter leaves the task out", async () => {
      await shown(board(9));
      act(() => rowOpen("Part 4").click());
      await flush();
      const before = keys();
      act(() => present(document.querySelector<HTMLElement>(".tasks__row-label"), "a label").click());
      await flush();
      const left = keys().filter((key) => key !== "task-24");
      expect(await close()).toBe(before.slice(before.indexOf("task-24")).find((key) => left.includes(key)));
    });
  });

  it("keeps the keyboard on the side where the person is: the list, a row, its card, and back", async () => {
    const rig = boardRig();
    const { render } = await shown(shownAt(1, 9), rig);
    const focused = () => document.activeElement?.closest(".tasks__row")?.querySelector(".tasks__row-id")?.textContent ?? document.activeElement?.className;
    const press = async (key: string, code = key, init: KeyboardEventInit = {}) => {
      act(() => void present(document.activeElement, "the focus").dispatchEvent(new KeyboardEvent("keydown", { key, code, bubbles: true, cancelable: true, ...init })));
      await flush();
      render();
      await flush();
    };
    // Not on the ×: an Enter would close what was just opened.
    expect(focused()).toBe("tasks__list");
    const ids = Array.from(document.querySelectorAll(".tasks__row .tasks__row-id")).map((id) => id.textContent);
    expect(ids.length).toBeGreaterThan(1);
    for (const id of ids) {
      await press("ArrowDown");
      expect([focused(), focus?.taskId]).toEqual([id, id]);
    }
    await press("Tab");
    expect(focused()).toBe("tasks__detail-body");
    await press("Tab", "Tab", { shiftKey: true });
    expect(focused()).toBe(ids[ids.length - 1]);
    await press("Tab");
    await press("k", "KeyK");
    expect([focused(), focus?.taskId]).toEqual(["tasks__detail-body", ids[ids.length - 2]]);
    await press("Escape");
    expect([focused(), focus]).toEqual([ids[ids.length - 2], null]);
    // The next step goes on from there, not from the top.
    await press("ArrowDown");
    expect([focused(), focus?.taskId]).toEqual([ids[ids.length - 1], ids[ids.length - 1]]);
  });

  it("starts on the card of the task it is opened on, and leaves a comment being typed the keyboard when the board changes", async () => {
    focus = on("task-1");
    const { publish } = await shown(shownAt(2, 14));
    expect(document.activeElement?.className).toBe("tasks__detail-body");
    // Marked for the style: no ring round half the window.
    expect(document.activeElement?.matches("[data-handoff]")).toBe(true);
    const composer = present(document.querySelector<HTMLTextAreaElement>(".tasks__detail textarea"), "the comment field");
    act(() => composer.focus());
    publish(heardDelta(2, 14));
    await flush();
    expect(document.activeElement).toBe(composer);
  });

  it("gives the keyboard back to the button a window was opened by, pressed with the mouse too, and to the chip of the filter picked", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-1");
    await shown(shownAt(1, 11));
    /** WebKit gives a pressed button no focus: it goes to the box around. */
    const pressed = async (button: HTMLElement) => {
      act(() => {
        button.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
        button.closest<HTMLElement>('[tabindex="-1"]')?.focus();
        button.click();
      });
      await flush();
    };
    const add = present(document.querySelector<HTMLElement>('.tasks__add[aria-label="Add a label"]'), "the + of the labels");
    await pressed(add);
    act(() => void present(document.activeElement, "the window's field").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(document.activeElement).toBe(add);
    // What opened it is no more: its place is what took it.
    await pressed(present(document.querySelector<HTMLElement>(".tasks__add-filter"), "+ filter"));
    act(() => present(document.querySelector<HTMLElement>(".palette__item"), "a label").click());
    await flush();
    expect(document.activeElement?.className).toContain("tasks__filter");
    await pressed(present(document.querySelector<HTMLElement>(".tasks__filter"), "the chip"));
    expect(document.activeElement?.className).toContain("tasks__add-filter");
  });

  it("a task asked for expanded has the keyboard on its card, taken from the list that goes, and not from a field of its own", async () => {
    const { render } = await shown(shownAt(1, 9));
    expect(document.activeElement?.className).toContain("tasks__list");
    const asked = async () => {
      focus = { ...on("task-1"), expanded: true };
      render();
      await flush();
      expect([document.querySelector(".tasks__detail--wide")?.getAttribute("aria-label"), document.querySelector(".tasks__list")]).toEqual(["Task task-1", null]);
    };
    await asked();
    expect(document.activeElement?.className).toBe("tasks__detail-body");
    await press("Expand");
    // In the list again, at its own row.
    expect(document.querySelector('.tasks__row-open[aria-pressed="true"]')).not.toBeNull();
    act(() => menuOf("task-1").click());
    act(() => menuItem("Rename").click());
    await flush();
    const title = present(document.querySelector<HTMLTextAreaElement>("textarea.tasks__detail-title-edit"), "the title's field");
    expect(document.activeElement).toBe(title);
    await asked();
    expect(document.activeElement).toBe(title);
  });

  it("a task asked for from outside takes the keyboard from the spotlight and from the form it closes", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const { render } = await shown(shownAt(1, 9));
    const over = [
      () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })),
      () => button("+ Task").click(),
    ];
    for (const up of over) {
      for (const how of [{}, { expanded: true as const }]) {
        act(up);
        await flush();
        expect(document.activeElement?.matches("input, textarea")).toBe(true);
        focus = { ...on("task-1"), ...how };
        render();
        await flush();
        expect(document.activeElement?.className).toBe("tasks__detail-body");
      }
    }
  });

  it("a card that comes late leaves the keyboard where the person went meanwhile", async () => {
    // Asked to open on a task the board does not show yet.
    focus = on("task-2");
    const { publish } = await shown(shownAt(1, 5));
    expect(document.querySelector(".tasks__detail")).toBeNull();
    const heading = present(document.querySelector<HTMLElement>(".tasks__list-item .tasks__group"), "a heading");
    act(() => heading.focus());
    publish(shownAt(1, 9));
    await flush();
    expect(document.querySelector('aside[aria-label="Task task-2"]')).not.toBeNull();
    expect(document.activeElement?.className).toContain("tasks__group");
  });

  it("gives the keyboard back to the task's menu when its title's field is left by a key", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 9));
    act(() => menuOf("task-1").click());
    act(() => menuItem("Rename").click());
    await flush();
    act(() => void present(document.querySelector("textarea.tasks__detail-title-edit"), "the title's field").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();
    expect(document.activeElement).toBe(menuOf("task-1"));
  });

  it("leaves the keyboard alone when the title's field is left by a press", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 9));
    act(() => menuOf("task-1").click());
    act(() => menuItem("Rename").click());
    await flush();
    // As a press elsewhere does it: the field is left before what was
    // pressed has the focus.
    act(() => present(document.querySelector<HTMLElement>("textarea.tasks__detail-title-edit"), "the title's field").blur());
    await flush();
    expect(document.querySelector("textarea.tasks__detail-title-edit")).toBeNull();
    expect(document.activeElement).not.toBe(menuOf("task-1"));
  });

  it("keeps the keys in an open picker: K leaves the open task, Escape the form and its draft", async () => {
    focus = on("task-2");
    await shown(shownAt(1, 9));
    const press = async (key: string, code: string) => {
      act(() => void present(document.activeElement, "the focus").dispatchEvent(new KeyboardEvent("keydown", { key, code, bubbles: true, cancelable: true })));
      await flush();
    };
    const list = () => document.querySelector('[role="listbox"]');
    act(() => present(pickerNamed("Status"), "the status picker").click());
    await press("k", "KeyK");
    expect([list() !== null, focus]).toEqual([true, on("task-2")]);
    await press("Escape", "Escape");
    expect([list(), focus]).toEqual([null, on("task-2")]);

    act(() => present(buttons().find((b) => b.textContent === NEW_TASK_LABEL), "the new-task button").click());
    await flush();
    const title = () => present(document.querySelector<HTMLTextAreaElement>(`.tasks__compose textarea[aria-label="${FIELD_WORDS.title}"]`), "the title");
    typeInto(title(), "Kept");
    await flush();
    act(() => present(pickerNamed(FIELD_WORDS.assignee, present(document.querySelector(".tasks__compose"), "the form")), "the assignee").click());
    // Its window: Escape takes it, and the form stands with what is typed.
    expect(document.querySelector(".palette")).not.toBeNull();
    await press("Escape", "Escape");
    expect([document.querySelector(".palette"), title().value]).toEqual([null, "Kept"]);
  });

  describe("the sessions the open task is named in", () => {
    /** `count` recorded sessions that name it, the first the last to move. */
    const ran = (count: number) => {
      const ids = Array.from({ length: count }, (_, at) => `s${at + 1}`);
      records = ids.map((sessionId) => ({ agent: "claude", sessionId, cwd: "/repo", team: "web", title: `Work ${sessionId}`, boundAt: "2026-12-01T10:00:00Z", state: "closed", endedAt: "2026-12-01T11:00:00Z" }));
      mentioned.now = ids.map((sessionId, at) => ({ agent: "claude", sessionId, reference: `/store/${sessionId}`, title: null, mtime: 1_000 - at, piece: "start \u0002task-2\u0003 now" }));
    };
    const board = () => shownAt(4, 27);
    const lines = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__session"));
    const names = () => lines().map((line) => line.querySelector("b")?.textContent);
    const headings = () => Array.from(document.querySelectorAll("aside h4")).map((heading) => heading.textContent);

    it("are on its card before the activity, the task's key marked in each; none, and the card says nothing", async () => {
      focus = on("task-2");
      const { render } = await shown(board());
      expect(headings()).toEqual(["Comments", "Activity"]);
      ran(2);
      render();
      await flush();
      await flush();
      expect(headings().slice(-3)).toEqual(["Comments", "Sessions", "Activity"]);
      expect(names()).toEqual(["Work s1", "Work s2"]);
      expect(lines()[0]?.querySelector("mark")?.textContent).toBe("task-2");
      expect(lines()[0]?.textContent).toContain("web");
    });

    it("are folded when more than three, opened and folded again by their heading", async () => {
      ran(5);
      focus = on("task-2");
      await shown(board());
      expect(headings()).toContain("Sessions 5");
      expect(lines()).toEqual([]);
      act(() => button("Sessions 5").click());
      expect(names()).toHaveLength(5);
      act(() => button("Sessions 5").click());
      expect(lines()).toEqual([]);
    });

    it("open their transcript over the dialog, to be read alone, and Escape puts it away and nothing else", async () => {
      ran(1);
      focus = on("task-2");
      const onClose = vi.fn();
      await shown(board(), boardRig(), teamedProjects()[0], false, onClose);
      await act(async () => present(lines()[0], "the session").click());
      const viewer = () => document.querySelector(".tasks__transcript .browser__viewer");
      expect(viewer()?.textContent).toContain("Take task-2");
      expect(transcript).toHaveBeenCalledWith("claude", "/store/s1", 0, 50);
      expect(Array.from(viewer()?.querySelectorAll("button") ?? []).map((one) => one.getAttribute("aria-label"))).toEqual(["Back to task-2"]);
      escapeOn();
      expect(viewer()).toBeNull();
      expect(document.querySelector('aside[aria-label="Task task-2"]')).not.toBeNull();
      expect(onClose).not.toHaveBeenCalled();
    });
  });

  describe("the labels of the open task", () => {
    const chips = () => [...document.querySelectorAll(".tasks__label--edit")].map((chip) => chip.firstChild?.textContent);
    const field = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette's field");
    const enter = () => act(() => void field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    const names = () => [...document.querySelectorAll(".palette__name")].map((name) => name.textContent);
    const openLabels = async () => {
      act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Add a label"]'), "the labels' +").click());
      await flush();
    };
    /** Life 1 at 11 with the labels `on` its task-1: a team of its words. */
    const labelled = (on: string[]) =>
      shownWith(1, 11, (tasks) => tasks.map((task) => (task.head.id === "task-1" ? { ...task, head: { ...task.head, labels: on } } : task)));
    const change = (one: unknown) => ({ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [one] });

    it("are added and taken off in one window, a new one made of what was typed, the one close to it left alone", async () => {
      onTestFinished(pinListViewport("palette__list", 400, 640, 34));
      focus = on("task-1");
      const { rig, publish } = await shown(labelled(["docs"]));
      expect(chips()).toEqual(["docs"]);
      await openLabels();
      typeInto(field(), "docs-lane");
      // Until the board has said how it would keep it the rows are those of
      // the text before, and Enter presses none of them.
      enter();
      await flush();
      expect(rig.intents).toEqual([]);
      expect(names()).toEqual(["Create label “docs-lane”", "docs"]);
      enter();
      await flush();
      expect(rig.intents).toEqual([change(addLabel("docs-lane"))]);
      publish(labelled(["docs", "docs-lane"]));
      await flush();
      // It joined, chosen, and the text finds it: nothing to make any more.
      expect(names()).toEqual(["docs-lane"]);
      expect(paletteOption("docs-lane").getAttribute("aria-checked")).toBe("true");
      typeInto(field(), "");
      await flush();
      act(() => paletteOption("docs").click());
      await flush();
      expect(lastOf(rig.intents)).toEqual(change(removeLabel("docs")));
      // The chip's own × does the same.
      act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Remove docs"]'), "docs's remove").click());
      await flush();
      expect(rig.intents).toHaveLength(3);
      expect(lastOf(rig.intents)).toEqual(change(removeLabel("docs")));
    });

    it("lose none to a text found inside another: the one it names is pressed, or the one it would make", async () => {
      onTestFinished(pinListViewport("palette__list", 400, 640, 34));
      focus = on("task-1");
      const board = labelled(["docs-old"]);
      const { rig } = await shown(board);
      await openLabels();
      // No label of the team yet: made, though the task's own is found first.
      typeInto(field(), "old");
      await flush();
      expect(names()).toEqual(["docs-old", "Create label “old”"]);
      enter();
      await flush();
      expect(rig.intents).toEqual([change(addLabel("old"))]);
      // Named in full: that very row, on the task as it is.
      typeInto(field(), "docs-old");
      await flush();
      enter();
      await flush();
      expect(lastOf(rig.intents)).toEqual(change(removeLabel("docs-old")));
    });

    it("say in the foot why the board would not have a text, and offer nothing to press", async () => {
      onTestFinished(pinListViewport("palette__list", 400, 640, 34));
      focus = on("task-1");
      const problem = { kind: "bad-label", label: "a/b", max: 24 } as const;
      await shown(labelled(["docs"]), boardRig({ measureLabel: (text) => Promise.resolve({ kept: text, problem: text === "a/b" ? problem : null }) }));
      await openLabels();
      typeInto(field(), "a/b");
      await flush();
      expect(names()).toEqual([]);
      expect(document.querySelector(".palette__note")?.textContent).toBe(refusalWords(problem, PERSON));
    });

    it("say the newer in the foot: a press refused, then a text the board would not have, then the press again", async () => {
      onTestFinished(pinListViewport("palette__list", 400, 640, 34));
      focus = on("task-1");
      const problem = { kind: "bad-label", label: "a/b", max: 24 } as const;
      const refusal = { kind: "too-many-labels", max: 5 } as const;
      await shown(
        labelled(["docs"]),
        boardRig({
          intent: () => Promise.resolve({ kind: "refused", refusal }),
          measureLabel: (text) => Promise.resolve({ kept: text, problem: text === "a/b" ? problem : null }),
        }),
      );
      await openLabels();
      const note = () => document.querySelector(".palette__note")?.textContent;
      act(() => paletteOption("docs").click());
      await flush();
      expect(note()).toBe(refusalWords(refusal, PERSON));
      typeInto(field(), "a/b");
      await flush();
      expect(note()).toBe(refusalWords(problem, PERSON));
      typeInto(field(), "");
      await flush();
      expect(note()).toBe(refusalWords(refusal, PERSON));
    });

    it("land both when two are pressed before the first answer", async () => {
      onTestFinished(pinListViewport("palette__list", 400, 640, 34));
      const rig = boardRig({ intent: () => new Promise<Asked>(() => {}) });
      // The last life: team-1 has docs and site.
      focus = on("task-9");
      await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version), rig);
      await openLabels();
      act(() => paletteOption("docs").click());
      act(() => paletteOption("site").click());
      await flush();
      expect(rig.intents).toEqual(["docs", "site"].map((label) => ({ kind: "change", expectedAssignmentV: 0, id: "task-9", changes: [addLabel(label)] })));
    });
  });

  it("narrows the list from the header's + filter: a label of closed work too, and the chip in its place", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    // Life 1 at 11 with its task-1, the one labelled, done.
    await shown(shownWith(1, 11, (tasks) => tasks.map((task) => (task.head.id === "task-1" ? { ...task, head: { ...task.head, status: "done" } } : task))));
    act(() => button("+ filter").click());
    await flush();
    act(() => paletteOption("docs").click());
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(buttons().map((one) => one.textContent)).toContain("label: docs ✕");
    // The other of the two is still to be set.
    act(() => button("+ filter").click());
    await flush();
    expect([...document.querySelectorAll(".palette__section")].map((one) => one.textContent)).toEqual(["Assignee"]);
    act(() => paletteOption("Unassigned").click());
    await flush();
    expect(buttons().map((one) => one.textContent)).toEqual(expect.arrayContaining(["assignee: unassigned ✕", "label: docs ✕"]));
    expect(buttons().some((one) => one.textContent === "+ filter")).toBe(false);
    act(() => button("assignee: unassigned ✕").click());
    await flush();
    expect(buttons().map((one) => one.textContent)).toEqual(expect.arrayContaining(["+ filter", "label: docs ✕"]));
  });

  it("keeps the list's folds across closing and opening the dialog — the team's, in the project's view", async () => {
    const rig = boardRig();
    await shown(shownAt(1, 9), rig);
    const heading = (label: string) => groupHeading(label);
    // To do opens unfolded, Done folded — then the person turns both.
    act(() => heading("To do").click());
    act(() => heading("Done").click());
    await flush();
    expect(deckView.foldedGroups).toEqual({ "team-1": ["backlog", "todo", "cancelled"] });
    expect(settingsStore.current?.tasksBoard).toEqual(DEFAULT_SETTINGS.tasksBoard);
    act(() => root.unmount());
    root = createRoot(host);
    mount(rig)();
    await flush();
    expect(heading("To do").getAttribute("aria-expanded")).toBe("false");
    expect(heading("Done").getAttribute("aria-expanded")).toBe("true");
  });

  it("copies the open task's key from its menu, and says it when the clipboard would not take it", async () => {
    focus = on("task-1");
    await shown(shownAt(2, 1));
    const copy = async () => {
      act(() => menuOf("task-1").click());
      act(() => menuItem("Copy task-1").click());
      await flush();
    };
    writeText.mockRejectedValueOnce(new Error("no clipboard"));
    await copy();
    expect(panelAlert()).toBe("The id was not copied — try again; the log says why");
    await copy();
    expect(writeText).toHaveBeenLastCalledWith("task-1");
    expect(document.querySelector('[role="alert"]')).toBeNull();
  });

  it("duplicates the open task as a fresh one and opens the copy", async () => {
    const copy = heldIntent(appliedAs("task-4", viewAt(2, 15, "task-1")));
    const rig = boardRig({ intent: copy.intent });
    focus = on("task-1");
    const { publish } = await shown(shownAt(2, 15), rig);
    // The task's menu stands with its id and state, not among the window's controls.
    expect(menuOf("task-1").closest(".tasks__detail-tools")).toBeNull();
    expect(menuOf("task-1").closest(".tasks__detail-line")).not.toBeNull();
    const confirmCopy = () => {
      const dialog = present(document.querySelector('.confirm[role="dialog"]'), "the confirm");
      act(() => present(Array.from(dialog.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent === "Duplicate"), "button \"Duplicate\"").click());
    };
    // The menu only asks: nothing is made until the dialog's Duplicate.
    act(() => menuOf("task-1").click());
    act(() => menuItem("Duplicate").click());
    await flush();
    expect(document.querySelector('.confirm[role="dialog"] .confirm__title')?.textContent).toBe("Duplicate task-1");
    expect(rig.intents).toEqual([]);
    confirmCopy();
    expect(rig.intents).toEqual([{ kind: "duplicate", expectedAssignmentV: 0, id: "task-1", uid: expect.any(String) }]);
    // While that copy is on its way, the menu offers no second one.
    act(() => menuOf("task-1").click());
    const again = menuItem("Duplicate");
    expect(again.disabled || again.getAttribute("aria-disabled") === "true").toBe(true);
    copy.release();
    await flush();
    // The copy opens; once the board shows it, the link says which it is.
    expect(focus).toEqual(on("task-4"));
    publish(heardDelta(2, 15));
    await flush();
    const copyCard = present(document.querySelector('aside[aria-label="Task task-4"]'), "the copy's card");
    expect(text()).toContain("Copied from");
    // Its source's title, and held by no one.
    expect(copyCard.querySelector(".tasks__detail-title")?.textContent).toBe("Write the whole brief");
    expect(pickerNamed(FIELD_WORDS.assignee, copyCard)?.querySelector(".dropdown__label")?.textContent).toBe(POOL_LABEL);
  });

  it("closes a role picker when a release and reassignment give the same role to another team", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-3");
    const { rig, publish } = await shown(shownAt(2, 14));
    const pick = async () => {
      act(() => present(pickerNamed(FIELD_WORDS.assignee), "the Assignee field").click());
      await flush();
    };
    await pick();
    expect(text()).toContain("Team web");
    const previous = paletteOption("lead");
    publish(shownAt(2, 15));
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(pickerNamed(FIELD_WORDS.assignee)).toBeNull();
    publish(shownWith(2, 16, (tasks) => tasks.map((task) => task.head.id === "task-3"
      ? { ...task, head: { ...task.head, teamId: "team-1", assignmentV: 2 } }
      : task)));
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(previous.isConnected).toBe(false);
    expect(rig.intents).toEqual([]);
    await pick();
    expect(text()).toContain("Team api");
    act(() => paletteOption("lead").click());
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", id: "task-3", expectedAssignmentV: 2, changes: [{ kind: "assign", assignee: "lead" }] }]);
  });

  it("transfers the open task from its menu: the team picked first, then the confirm, which stays with a refusal and keeps the panel open once it is done", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    let refuses = true;
    const rig = boardRig({ intent: async () => (refuses ? { kind: "refused", refusal: { kind: "transfer-same-team" } } : appliedAs(null)) });
    stageTeam = "team-2";
    focus = on("task-3");
    await shown(shownAt(2, 14), rig);
    const confirm = () => document.querySelector<HTMLElement>('.confirm[role="dialog"]');
    const move = () => present(Array.from(present(confirm(), "the confirm").querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent === "Assign"), "button \"Assign\"");
    act(() => menuOf("task-3").click());
    act(() => menuItem("Change team").click());
    await flush();
    // The current team is omitted. The project is also a destination.
    expect(confirm()).toBeNull();
    expect(Array.from(document.querySelectorAll(".palette__name")).map((name) => name.textContent)).toEqual(["api", "keepdeck", "No team"]);
    act(() => paletteOption("api").click());
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(confirm()?.querySelector(".confirm__title")?.textContent).toBe("Change team for task-3");
    expect(confirm()?.textContent).toContain("Assign task-3 to api?");
    act(() => move().click());
    await flush();
    // Refused: the reason is said where it was asked, and it may be asked again.
    expect(confirm()?.querySelector('[role="alert"]')?.textContent).toContain("That team already has this task");
    expect(focus).toEqual(on("task-3"));
    refuses = false;
    act(() => move().click());
    await flush();
    const handover = { kind: "reassignTeam", id: "task-3", to: "team-1", expectedAssignmentV: 0 };
    expect(rig.intents).toEqual([handover, handover]);
    expect(confirm()).toBeNull();
    expect(focus).toEqual(on("task-3"));
  });

  it("renames the open task in place — a double click on its title, or Rename in its menu", async () => {
    const rig = boardRig();
    focus = on("task-2");
    const { publish } = await shown(shownAt(2, 3), rig);
    const panel = () => present(document.querySelector('aside[aria-label="Task task-2"]'), "task-2's panel");
    const typeAndEnter = (value: string) => {
      // A wrapping field — the title may run to several lines.
      const field = present(panel().querySelector<HTMLTextAreaElement>("textarea.tasks__detail-title-edit"), "the title's field");
      typeInto(field, value);
      act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    };
    act(() => void present(panel().querySelector(".tasks__detail-title"), "the title").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    typeAndEnter("Review both briefs");
    await flush();
    expect(lastOf(rig.intents)).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [{ kind: "title", to: "Review both briefs" }] });
    publish(heardDelta(2, 3));
    await flush();
    expect(panel().querySelector(".tasks__detail-title")?.textContent).toBe("Review both briefs");
    act(() => menuOf("task-2").click());
    act(() => menuItem("Rename").click());
    typeAndEnter("Review it");
    await flush();
    expect(lastOf(rig.intents)).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [{ kind: "title", to: "Review it" }] });
  });

  it("keeps a refused rename open on what was typed, the reason under it, and asks again when pressed again", async () => {
    const refusal = { kind: "field-cap", field: "title", max: 120, length: 121 } as const;
    const rig = boardRig({ intent: () => Promise.resolve({ kind: "refused", refusal }) });
    focus = on("task-2");
    await shown(shownAt(2, 3), rig);
    const field = () => present(document.querySelector<HTMLTextAreaElement>("textarea.tasks__detail-title-edit"), "the title's field");
    const enter = async () => {
      act(() => void field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
      await flush();
    };
    act(() => menuOf("task-2").click());
    act(() => menuItem("Rename").click());
    typeInto(field(), "x".repeat(121));
    await enter();
    expect(field().value).toBe("x".repeat(121));
    expect(field().closest(".tasks__field")?.querySelector('[role="alert"]')?.textContent).toBe(refusalWords(refusal, PERSON));
    await enter();
    expect(rig.intents).toHaveLength(2);
    expect(field().value).toBe("x".repeat(121));
    // Its × is pressed with the keyboard still in the field, and sends
    // nothing; nor does going on to the comment, which keeps the keyboard.
    const dismiss = present(document.querySelector<HTMLButtonElement>('button[aria-label="Dismiss"]'), "its ×");
    const press = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    act(() => void dismiss.dispatchEvent(press));
    expect(press.defaultPrevented).toBe(true);
    act(() => dismiss.click());
    expect(panelAlert()).toBeUndefined();
    const composer = present(document.querySelector<HTMLTextAreaElement>(".tasks__detail-composer textarea"), "the comment's field");
    act(() => composer.focus());
    await flush();
    expect(rig.intents).toHaveLength(2);
    expect(document.activeElement).toBe(composer);
    expect(field().value).toBe("x".repeat(121));
  });

  it("leaves the keyboard where the person went while the title they left was being refused", async () => {
    const refusal = { kind: "field-cap", field: "title", max: 120, length: 121 } as const;
    focus = on("task-2");
    await shown(shownAt(2, 3), boardRig({ intent: () => Promise.resolve({ kind: "refused", refusal }) }));
    act(() => menuOf("task-2").click());
    act(() => menuItem("Rename").click());
    typeInto(present(document.querySelector<HTMLTextAreaElement>("textarea.tasks__detail-title-edit"), "the title's field"), "x".repeat(121));
    const composer = present(document.querySelector<HTMLTextAreaElement>(".tasks__detail-composer textarea"), "the comment's field");
    act(() => composer.focus());
    await flush();
    expect(panelAlert()).toBe(refusalWords(refusal, PERSON));
    expect(document.querySelector("textarea.tasks__detail-title-edit")).not.toBeNull();
    expect(document.activeElement).toBe(composer);
  });

  it("says why a field's change was refused in that field, until its × or another task", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 9), boardRig({ intent: () => Promise.resolve({ kind: "refused", refusal: { kind: "self-blocker" } }) }));
    const pickPriority = async () => {
      act(() => present(pickerNamed("Priority"), "the priority").click());
      act(() => present([...document.querySelectorAll<HTMLElement>('[role="option"]')].find((option) => option.textContent === "High"), "High").click());
      await flush();
    };
    await pickPriority();
    expect(panelAlert()).toBe("A task cannot block itself");
    expect(document.querySelector(".tasks__card-keys .tasks__field-refusal")).not.toBeNull();
    act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Dismiss"]'), "its ×").click());
    expect(panelAlert()).toBeUndefined();
  });

  it("counts a rename as it is typed, and asks the board nothing of a title that is only read", async () => {
    const measured = vi.fn();
    const cap = publishedFacts().caps.title;
    const rig = boardRig({
      measure: (field, typed) => {
        if (field === "title") measured(typed);
        return Promise.resolve({ kept: typed.length, cap, problem: null });
      },
    });
    focus = on("task-2");
    await shown(shownAt(2, 3), rig);
    expect(measured).not.toHaveBeenCalled();
    act(() => menuOf("task-2").click());
    act(() => menuItem("Rename").click());
    await flush();
    const field = present(document.querySelector<HTMLTextAreaElement>("textarea.tasks__detail-title-edit"), "the title's field");
    const count = () => present(document.getElementById(present(field.getAttribute("aria-describedby"), "what describes the field")), "the count");
    expect(count().textContent).toBe(`${field.value.length}/${cap}`);
    typeInto(field, "x".repeat(cap + 1));
    await flush();
    expect(count().textContent).toBe(`${cap + 1}/${cap}`);
    expect(count().className).toContain("tasks__count--over");
  });

  it("peels one layer per Escape: a confirm over the task, then the field inside it, each its own", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 5));
    act(() => menuOf("task-1").click());
    act(() => menuItem("Duplicate").click());
    expect(document.querySelector('.confirm[role="dialog"]')).not.toBeNull();
    escapeOn();
    await flush();
    // The confirm went; the task stayed open.
    expect(document.querySelector('.confirm[role="dialog"]')).toBeNull();
    expect(focus).toEqual(on("task-1"));
    // The title's field: its Escape ends the edit, and only that.
    act(() => void present(document.querySelector('aside[aria-label="Task task-1"] .tasks__detail-title'), "the title").dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    escapeOn(present(document.querySelector("textarea.tasks__detail-title-edit"), "the title's field"));
    await flush();
    expect(document.querySelector("textarea.tasks__detail-title-edit")).toBeNull();
    expect(focus).toEqual(on("task-1"));
  });

  it("J under a confirm leaves it, and its task, where they are", async () => {
    focus = on("task-1");
    await shown(shownAt(2, 1));
    act(() => menuOf("task-1").click());
    act(() => menuItem("Duplicate").click());
    act(() => void document.body.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyJ", key: "j", bubbles: true })));
    await flush();
    expect(focus).toEqual(on("task-1"));
    expect(document.querySelector('.confirm[role="dialog"]')).not.toBeNull();
  });

  it("a link to another task takes the confirm with it, and the way back does not bring it again", async () => {
    focus = on("task-1");
    const { render } = await shown(shownAt(2, 1));
    act(() => menuOf("task-1").click());
    act(() => menuItem("Duplicate").click());
    expect(document.querySelector('.confirm[role="dialog"]')).not.toBeNull();
    for (const id of ["task-2", "task-1"]) {
      focus = on(id);
      render();
      await flush();
      expect(document.querySelector(`aside[aria-label="Task ${id}"]`)).not.toBeNull();
      expect(document.querySelector('.confirm[role="dialog"]')).toBeNull();
    }
  });

  it("creates project work before the first team exists, with no role or team to pick", async () => {
    stageTeam = null;
    const [project] = teamedProjects();
    const { rig } = await shown(shownAt(1, 1), boardRig(), { ...project, teams: [], panes: [] });
    expect(teamPicked()).toBe("All teams");
    await press("+ Task");
    expect(pickerNamed(FIELD_WORDS.assignee)).toBeNull();
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field"), "Plan the release");
    await flush();
    await press("Create task");
    expect(rig.intents).toEqual([{
      kind: "create",
      task: { title: "Plan the release", body: "", assignment: "none", priority: "normal", status: "todo" },
      uid: expect.any(String),
    }]);
  });

  it("creates a task from the form as the person and opens it", async () => {
    const rig = boardRig({ intent: () => Promise.resolve(appliedAs("task-2", viewAt(1, 7, "task-1"))) });
    const { publish } = await shown(shownAt(1, 7), rig);
    act(() => button("+ Task").click());
    await flush();
    const title = present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field");
    typeInto(title, "Review the brief");
    await flush();
    // The title's count under it: what the board keeps of its cap.
    expect(title.parentElement?.querySelector(".tasks__count")?.textContent).toBe("16/120");
    act(() => button("Create task").click());
    await flush();
    expect(rig.intents).toEqual([
      {
        kind: "create",
        task: { title: "Review the brief", body: "", assignee: null, priority: "normal", status: "todo", teamId: "team-1" },
        uid: expect.any(String),
      },
    ]);
    expect(focus).toEqual(on("task-2"));
    publish(heardDelta(1, 7));
    await flush();
    expect(document.querySelector('aside[aria-label="Task task-2"]')).not.toBeNull();
    expect(text()).toContain("by you");
    // What comes next, until another task opens.
    const next = () => document.querySelector(".tasks__hand-over");
    expect(next()?.textContent).toContain("The board tells no one: ask the lead to hand task-2 over");
    expect(next()?.querySelector("button:last-child")?.textContent).toBe("Copy task-2");
    act(() => rowOpen(viewAt(1, 7, "task-1").head.title).click());
    await flush();
    expect(next()).toBeNull();
  });

  it("two presses of Create make one task, and a refusal frees the button for another", async () => {
    const held = heldIntent({ kind: "refused", refusal: { kind: "not-on-team" } });
    const rig = boardRig({ intent: held.intent });
    await shown(shownAt(1, 7), rig);
    act(() => button("+ Task").click());
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field"), "Review the brief");
    await flush();
    act(() => {
      button("Create task").click();
      button("Create task").click();
    });
    expect(button("Create task").disabled).toBe(true);
    expect(document.querySelector('aside[aria-label="New task"]')?.getAttribute("aria-busy")).toBe("true");
    act(() => button("Create task").click());
    expect(rig.intents).toHaveLength(1);
    held.release();
    await flush();
    await flush();
    // Refused: the form stands as it was typed, and may be sent again.
    expect(text()).toContain("outside your team");
    expect(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]')?.value).toBe("Review the brief");
    expect(button("Create task").disabled).toBe(false);
    act(() => button("Create task").click());
    expect(rig.intents).toHaveLength(2);
    await flush();
  });

  it("says what is wrong with a title only once the board measured what was typed", async () => {
    const answers: (() => void)[] = [];
    const rig = boardRig({
      measure: (field, typed) =>
        new Promise((resolve) => {
          const answer = () => resolve({ kept: typed.length, cap: 120, problem: field === "title" && typed === "" ? { kind: "blank", field } : null });
          answers.push(answer);
        }),
    });
    const answered = async () => {
      for (const answer of answers.splice(0)) answer();
      await flush();
    };
    await shown(shownAt(1, 7), rig);
    act(() => button("+ Task").click());
    await answered();
    const title = present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field");
    const problem = () => {
      const said = document.querySelector(".tasks__compose .tasks__field-problem");
      return said && [said.textContent, said.classList.contains("tasks__field-problem--quiet") ? "a hint" : "an error"];
    };
    expect(problem()).toEqual(["Title must not be blank", "a hint"]);
    // The first letter, while the answer held is still the empty title's.
    typeInto(title, "R");
    await flush();
    expect(problem()).toEqual(["Title must not be blank", "a hint"]);
    await answered();
    expect(problem()).toBeNull();
    typeInto(title, "");
    await flush();
    await answered();
    expect(problem()).toEqual(["Title must not be blank", "an error"]);
    expect(button("Create task").disabled).toBe(true);
  });

  it("an epic's card lists its tasks, refuses Done in words while one is open, and makes a new task in it", async () => {
    const rig = offeringRig({});
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-6");
    await shown(shownAt(3, 5), rig);
    const card = () => present(document.querySelector<HTMLElement>('aside[aria-label="Task task-6"]'), "the epic's card");
    expect(card().querySelector(".tasks__detail-meta")?.textContent).toMatch(/^EPIC by /);
    expect([...card().querySelectorAll(".tasks__link-row .tasks__row-title")].map((t) => t.textContent)).toEqual(["Write the whole brief"]);
    expect(card().querySelector(".tasks__links-progress-words")?.textContent).toBe("0 of 1 done1 to do");
    // The status menu: Done shown, refused, and why.
    act(() => present(pickerNamed("Status"), "the status picker").click());
    await flush();
    const done = present(Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]')).find((o) => o.textContent === "Done"), "option \"Done\"");
    expect(done.getAttribute("aria-disabled")).toBe("true");
    expect(document.querySelector(".dropdown__note")?.textContent).toBe("This task still has open work under it — task-1 (to do); close or move it first");
    expect(document.querySelector(".dropdown__note .tasks__key-word")?.textContent).toBe("task-1");
    act(() => present(pickerNamed("Status"), "the status picker").click());
    await flush();
    // A new task made of its links' window goes under it.
    await press("Add a link");
    typeInto(paletteField(), "Fix the index");
    await flush();
    await paletteEnter();
    expect(rig.intents).toEqual([{ kind: "create", task: { title: "Fix the index", parent: "task-6", parentAssignmentV: 0, teamId: "team-1" }, uid: expect.any(String) }]);
  });

  it("puts a task under a parent from the window of its links, and out of it by No parent there", async () => {
    const rig = offeringRig({ parents: ["task-6"] });
    focus = on("task-1");
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const { publish } = await shown(shownAt(3, 3), rig);
    await linksAs("Parent");
    // A name mistyped finds nothing, and Enter then asks nothing.
    typeInto(paletteField(), "shpi");
    await flush();
    await paletteEnter();
    expect([paletteRows(), rig.intents]).toEqual([[], []]);
    typeInto(paletteField(), "");
    await flush();
    act(() => paletteOption("Ship the docs").click());
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", expectedParent: "", parentAssignmentV: 0, changes: [{ kind: "parent", to: "task-6" }] }]);
    publish(heardDelta(3, 3));
    await flush();
    // The parent stands over the title, and opens.
    expect(document.querySelector('aside[aria-label="Task task-1"] .tasks__path')?.textContent).toContain("task-6");
    await linksAs("Parent");
    act(() => paletteOption("No parent").click());
    await flush();
    expect(lastOf(rig.intents)).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-1", expectedParent: "task-6", oldParentAssignmentV: 0, changes: [{ kind: "parent", to: null }] });
  });

  it("keeps what is typed and the focus through another kind of link, and Escape shuts only the window", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-5");
    await shown(shownAt(3, 3), offeringRig({ blockers: ["task-4"], "epic-tasks": ["task-1"] }));
    await press("Add a link");
    typeInto(paletteField(), "task");
    await flush();
    expect(paletteRows()).toEqual(["Write the whole brief", "Create “task”"]);
    const highlighted = () => document.querySelector(".palette__item--active .palette__name")?.textContent;
    act(() => void paletteField().dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true })));
    expect(highlighted()).toBe("Create “task”");
    act(() => paletteField().focus());
    const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    act(() => void button("Blocker").dispatchEvent(down));
    expect(down.defaultPrevented).toBe(true);
    await press("Blocker");
    expect([paletteField().value, paletteRows(), document.activeElement === paletteField()]).toEqual(["task", ["Another's task", "Create “task”"], true]);
    expect(highlighted(), "the task found, not Create still").toBe("Another's task");
    escapeOn(paletteField());
    await flush();
    expect([document.querySelector(".palette"), document.querySelector('aside[aria-label="Task task-5"]') !== null]).toEqual([null, true]);
  });

  const reassigned = () => shownWith(3, 4, (tasks) => tasks.map((task) => task.head.id === "task-5"
    ? { ...task, head: { ...task.head, assignmentV: 1, assignee: "impl-1" } }
    : task));

  it("restores only the link text after reassignment and forgets it on Escape", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-5");
    const offered = { blockers: ["task-4"] };
    const { publish } = await shown(shownAt(3, 3), offeringRig(offered));
    await linksAs("Blocker");
    typeInto(paletteField(), "task");
    await flush();
    expect(paletteRows()).toEqual(["Another's task", "Create “task”"]);
    offered.blockers = ["task-1"];
    publish(reassigned());
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    await linksAs("Blocker");
    expect([paletteField().value, paletteRows()]).toEqual(["task", ["Write the whole brief", "Create “task”"]]);
    escapeOn(paletteField());
    await flush();
    await linksAs("Blocker");
    expect(paletteField().value).toBe("");
  });

  it("forgets an interrupted link title when its creation succeeds after reassignment", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-5");
    const answers: ((asked: Asked) => void)[] = [];
    const rig = offeringRig({}, { intent: () => new Promise((resolve) => answers.push(resolve)) });
    const { publish } = await shown(shownAt(3, 3), rig);
    await linksAs("Blocker");
    typeInto(paletteField(), "Fix the index");
    await flush();
    await paletteEnter();
    publish(reassigned());
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    act(() => present(answers[0], "the linked task")(appliedAs("task-9", viewAt(3, 3, "task-1"))));
    await flush();
    await linksAs("Blocker");
    expect(paletteField().value).toBe("");
  });

  it("makes blockers one after another of what is typed: one at a time, the text gone once its task is there, a later one kept", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const answers: ((asked: Asked) => void)[] = [];
    const rig = offeringRig({ blockers: ["task-4"] }, { intent: () => new Promise((resolve) => answers.push(resolve)) });
    focus = on("task-5");
    await shown(shownAt(3, 3), rig);
    await linksAs("Blocker");
    typeInto(paletteField(), " Fix the index ");
    await flush();
    await paletteEnter();
    await paletteEnter();
    expect(rig.intents).toEqual([{ kind: "create", task: { title: "Fix the index", teamId: "team-1", blocksAssignmentV: 0 }, uid: expect.any(String), blocks: "task-5" }]);
    act(() => present(answers[0], "the first intent")(appliedAs("task-9", viewAt(3, 3, "task-1"))));
    await flush();
    expect(paletteField().value).toBe("");
    // An Enter meant for the one just made takes no other task.
    await paletteEnter();
    expect([rig.intents.length, document.querySelector(".palette") !== null, document.querySelector(".palette__item--active")]).toEqual([1, true, null]);
    typeInto(paletteField(), "Then this");
    await flush();
    await paletteEnter();
    typeInto(paletteField(), "And that");
    act(() => present(answers[1], "the second intent")(appliedAs("task-10", viewAt(3, 3, "task-1"))));
    await flush();
    expect([rig.intents.length, paletteField().value]).toEqual([2, "And that"]);
  });

  it("says in the window why a new task was not made, its text staying there to be sent again", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const rig = offeringRig({}, { intent: () => Promise.resolve({ kind: "refused", refusal: { kind: "self-blocker" } }) });
    focus = on("task-5");
    await shown(shownAt(3, 3), rig);
    await press("Add a link");
    typeInto(paletteField(), "Fix the index");
    await flush();
    await paletteEnter();
    expect([paletteField().value, document.querySelector(".palette__note")?.textContent]).toEqual(["Fix the index", expect.stringContaining("A task cannot block itself")]);
    await paletteEnter();
    expect(rig.intents).toHaveLength(2);
  });

  it("asks nothing for Enter on a task nobody holds, a letter typed and deleted before it, and hands the focus back", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    focus = on("task-1");
    const { rig } = await shown(shownAt(3, 4));
    const assignee = () => present(pickerNamed("Assignee", present(document.querySelector('aside[aria-label="Task task-1"]'), "task-1's card")), "the Assignee field");
    expect(assignee().querySelector(".dropdown__label")?.textContent).toBe("unassigned");
    act(() => assignee().click());
    await flush();
    const field = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette's field");
    typeInto(field(), "l");
    typeInto(field(), "");
    await flush();
    act(() => void field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    await flush();
    expect([document.querySelector(".palette"), rig.intents]).toEqual([null, []]);
    expect(document.activeElement).toBe(assignee());
  });

  it("gives a new task its parent and its assignee from the windows of the card, asking the board only at Create", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const rig = boardRig();
    await shown(shownAt(3, 4), rig);
    act(() => button("+ Task").click());
    await flush();
    const form = () => present(document.querySelector('aside[aria-label="New task"]'), "the form");
    const pick = async (field: string, row: string) => {
      act(() => present(pickerNamed(field, form()), `the ${field} field`).click());
      await flush();
      act(() => paletteOption(row).click());
      await flush();
      expect(document.querySelector(".palette")).toBeNull();
      return pickerNamed(field, form())?.querySelector(".dropdown__label")?.textContent;
    };
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field"), "Fix the index");
    expect(await pick("Parent", "Ship the docs")).toBe("task-6 · Ship the docs");
    expect(await pick("Assignee", "impl-1")).toBe("impl-1");
    expect(rig.intents).toEqual([]);
    act(() => button("Create task").click());
    await flush();
    expect(lastOf(rig.intents)).toMatchObject({ kind: "create", task: { title: "Fix the index", parent: "task-6", assignee: "impl-1" } });
  });

  it("gives a new task its labels, blockers and artifacts from the same windows, the blockers asked for under the parent picked", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    registry.rows = [{ id: "kd-tasks", title: "KeepDeck Tasks" }];
    const asked: unknown[] = [];
    const refusal: Asked = { kind: "refused", refusal: { kind: "cyclic-epic", id: "task-6", ids: ["task-4"] } };
    const rig = boardRig({
      newBlockers: (...ask) => {
        asked.push(ask);
        return Promise.resolve({ life: 3, version: 4, rev: null, answer: ["task-1", "task-4"] });
      },
      measureLabel: (text) => Promise.resolve({ kept: text.trim().toLowerCase().replace(/\s+/g, "-"), problem: null }),
      intent: () => Promise.resolve(refusal),
    });
    await shown(shownAt(3, 4), rig);
    act(() => button("+ Task").click());
    await flush();
    const form = () => present(document.querySelector('aside[aria-label="New task"]'), "the form");
    const field = (name: string) => present(pickerNamed(name, form()), `the ${name} field`);
    const said = (name: string) => field(name).querySelector(".dropdown__label")?.textContent;
    const open = async (name: string) => {
      act(() => field(name).click());
      await flush();
    };
    const search = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette's field");
    const press = (key: string) => act(() => void search().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field"), "Fix the index");
    await open("Parent");
    act(() => paletteOption("Ship the docs").click());
    await open("Labels");
    act(() => paletteOption("docs").click());
    typeInto(search(), "Copy Edit");
    await flush();
    press("Enter");
    await flush();
    expect(paletteOption("copy-edit").getAttribute("aria-checked")).toBe("true");
    escapeOn(search());
    await open("Blocked by");
    act(() => paletteOption("Another's task").click());
    escapeOn(search());
    await open("Artifacts");
    act(() => paletteOption("KeepDeck Tasks").click());
    escapeOn(search());
    await flush();
    const held = () => ["Parent", "Labels", "Blocked by", "Artifacts"].map(said);
    const whole = ["task-6 · Ship the docs", "docs, copy-edit", "task-4 · Another's task", "KeepDeck Tasks"];
    expect(held()).toEqual(whole);
    expect([asked, rig.intents]).toEqual([[["ws-1", "task-6"]], []]);
    act(() => button("Create task").click());
    await flush();
    expect(rig.intents).toEqual([
      expect.objectContaining({ kind: "create", task: expect.objectContaining({ parent: "task-6", labels: ["docs", "copy-edit"], blockedBy: ["task-4"], artifacts: ["kd-tasks"] }) }),
    ]);
    // Refused, the task it is about named, in the form: the draft stands as
    // it was.
    expect(form().querySelector('[role="alert"]')?.textContent).toContain("task-4 comes after task-6");
    expect(held()).toEqual(whole);
  });

  it("opens a new task's blockers again on the first not picked, though the board answers after the picked are drawn", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    let answer: (() => void) | null = null;
    const rig = boardRig({
      newBlockers: () => new Promise((done) => (answer = () => done({ life: 3, version: 4, rev: null, answer: ["task-1", "task-4"] }))),
    });
    await shown(shownAt(3, 4), rig);
    act(() => button("+ Task").click());
    await flush();
    const field = () => present(pickerNamed("Blocked by", present(document.querySelector('aside[aria-label="New task"]'), "the form")), "the blockers' field");
    const search = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette's field");
    const offered = async () => {
      act(() => field().click());
      await flush();
      act(() => present(answer, "the board asked")());
      await flush();
    };
    await offered();
    act(() => paletteOption("Another's task").click());
    escapeOn(search());
    await offered();
    act(() => void search().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    await flush();
    expect(field().querySelector(".dropdown__label")?.textContent).toBe("task-4, task-1");
  });

  describe("the search of the list", () => {
    const field = () => present(document.querySelector<HTMLInputElement>(".tasks__search"), "the search field");
    const cmdF = () => {
      const event = new KeyboardEvent("keydown", { key: "а", code: "KeyF", metaKey: true, bubbles: true, cancelable: true });
      act(() => void window.dispatchEvent(event));
      return event.defaultPrevented;
    };
    const ids = () => [...document.querySelectorAll(".tasks__list .tasks__row-id")].map((id) => id.textContent);
    const card = () => document.querySelector(".tasks__detail")?.getAttribute("aria-label") ?? null;
    /** A board that finds `hits` for whatever is typed. */
    const finding = (hits: readonly (Partial<Match> & { id: string })[], more = false) =>
      boardRig({
        search: () => Promise.resolve({ life: 3, version: 5, rev: 1, answer: { hits: hits.map((hit) => ({ number: false, title: [], snippet: null, ...hit })), more } }),
      });
    const search = async (text: string) => {
      typeInto(field(), text);
      await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
      await flush();
    };

    it("narrows by ⌘F and a text, marks what was found, and Escape takes the text, then the field, then the dialog", async () => {
      const onClose = vi.fn();
      await shown(
        shownAt(3, 5),
        finding([{ id: "task-1", title: [{ text: "Write", hit: true }, { text: " the whole brief", hit: false }] }, { id: "task-4", snippet: { from: { kind: "brief" }, pieces: [{ text: "…to ", hit: false }, { text: "write", hit: true }] } }]),
        teamedProjects()[0],
        false,
        onClose,
      );
      const all = ids();
      expect(cmdF()).toBe(true);
      expect(document.activeElement).toBe(field());
      await search("write");
      expect(ids()).toEqual(all.filter((id) => ["task-1", "task-4"].includes(id ?? "")));
      expect([...document.querySelectorAll(".kd-mark")].map((mark) => mark.textContent).sort()).toEqual(["Write", "write"]);
      expect(document.querySelector(".tasks__row-found")?.textContent).toBe("in the brief …to write");
      escapeOn(field());
      await flush();
      expect([field().value, ids(), onClose.mock.calls]).toEqual(["", all, []]);
      escapeOn(field());
      await flush();
      expect([document.activeElement === field(), onClose.mock.calls]).toEqual([false, []]);
      escapeOn();
      expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("lets Escape take the card first, then the text, and a letter typed walks no row", async () => {
      const onClose = vi.fn();
      focus = on("task-1");
      await shown(shownAt(3, 5), finding([{ id: "task-1" }]), teamedProjects()[0], false, onClose);
      await search("write");
      act(() => void field().dispatchEvent(new KeyboardEvent("keydown", { key: "j", code: "KeyJ", bubbles: true, cancelable: true })));
      expect(card()).toBe("Task task-1");
      escapeOn();
      await flush();
      expect([card(), field().value]).toEqual([null, "write"]);
      escapeOn();
      await flush();
      expect([field().value, onClose.mock.calls]).toEqual(["", []]);
    });

    it("starts open whole, keeps no fold made in it, and gives the kept ones back", async () => {
      await shown(shownAt(3, 5), finding([{ id: "task-1" }]));
      const heading = () => groupHeading("To do");
      const all = ids();
      act(() => heading().click());
      await flush();
      const folded = ids();
      expect(folded).not.toContain("task-1");
      await search("write");
      expect(ids()).toEqual(["task-1"]);
      act(() => heading().click());
      await flush();
      expect(ids()).toEqual([]);
      act(() => heading().click());
      await flush();
      escapeOn(field());
      await flush();
      expect(ids()).toEqual(folded);
      act(() => heading().click());
      await flush();
      expect(ids()).toEqual(all);
    });

    it("says what it looked for when nothing is found, with a press that brings the list back", async () => {
      await shown(shownAt(3, 5), finding([]));
      const all = ids();
      await search("zzz");
      expect(document.querySelector(".tasks__placeholder-title")?.textContent).toBe("No task matches “zzz”");
      await press("Clear the filter");
      expect([field().value, ids()]).toEqual(["", all]);
      expect(document.activeElement?.classList.contains("tasks__list")).toBe(true);
    });

    it("says when only the best are shown", async () => {
      await shown(shownAt(3, 5), finding([{ id: "task-1" }], true));
      await search("w");
      expect([...document.querySelectorAll(".tasks__search-note")].map((note) => note.textContent)).toEqual(["Only the best matches are shown. Type more to narrow."]);
    });

    it("⌘F narrows a wide card first, and does nothing under a window or the form", async () => {
      focus = on("task-1");
      await shown(shownAt(3, 5));
      await press("Expand");
      cmdF();
      await flush();
      expect([card(), document.querySelector(".tasks__detail--wide"), document.activeElement === field()]).toEqual(["Task task-1", null, true]);
      field().blur();
      act(() => present(pickerNamed("Assignee"), "the assignee").click());
      await flush();
      expect(cmdF()).toBe(false);
      expect(document.activeElement).not.toBe(field());
      escapeOn(present(document.querySelector(".palette__field"), "the palette's field"));
      await flush();
      await press("+ Task");
      cmdF();
      await flush();
      expect(document.activeElement).not.toBe(field());
    });
  });

  describe("the spotlight", () => {
    const field = () => document.querySelector<HTMLInputElement>(".palette__field");
    const cmdK = async () => {
      act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "л", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })));
      await flush();
    };
    const enter = async () => {
      act(() => void present(field(), "the spotlight's field").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
      await flush();
    };
    const card = () => document.querySelector(".tasks__detail:not(.tasks__compose)")?.getAttribute("aria-label") ?? null;
    const title = () => document.querySelector<HTMLTextAreaElement>('.tasks__compose textarea[aria-label="Title"]');
    const sections = () => [...document.querySelectorAll(".palette__section")].map((one) => one.textContent);
    let restore = () => {};
    beforeEach(() => {
      restore = pinListViewport("palette__list", 400, 640, 34);
      deckView.recentTasks = [];
    });
    afterEach(() => restore());

    it("opens a task of another team on its board, and stays there once it is put away", async () => {
      await shown(shownAt(4, 27));
      await cmdK();
      typeInto(present(field(), "the field"), "6");
      // Before the search is asked: the number is on the page.
      await enter();
      expect([field(), card()]).toEqual([null, "Task task-6"]);
      expect(document.activeElement?.classList.contains("tasks__detail-body")).toBe(true);
      escapeOn();
      await flush();
      expect([card(), [...document.querySelectorAll(".tasks__list .tasks__row-id")].map((id) => id.textContent)]).toEqual([null, ["task-6"]]);
    });

    it("draws how far a parent's subtasks have come beside who has it, one picture to a reader", async () => {
      focus = on("task-2");
      await shown(shownAt(4, 27));
      await cmdK();
      const drawn = [...document.querySelectorAll(".palette__item .tasks__subtasks")].map((one) => [one.getAttribute("role"), one.textContent, one.nextElementSibling?.className]);
      expect(drawn).toEqual([["img", expect.stringMatching(/^\d+\/\d+$/), "palette__aside"]]);
    });

    it("waits for search, then confirms the title in the palette for the selected team", async () => {
      const { rig } = await shown(shownAt(4, 27), boardRig({
        search: async () => ({ life: 4, version: 27, rev: 1, answer: { hits: [], more: false } }),
        intent: async () => ({ kind: "not-sent" }),
      }));
      await cmdK();
      typeInto(present(field(), "the field"), "A wallet");
      await enter();
      expect([field()?.value, title()]).toEqual(["A wallet", null]);
      await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
      expect(document.querySelector(".palette__note")?.textContent).toBe("No task matches “A wallet”");
      await enter();
      expect([field()?.placeholder, field()?.value, title()]).toEqual(["Task title…", "A wallet", null]);
      expect(document.activeElement).toBe(field());
      typeInto(present(field(), "the title"), "A red wallet");
      escapeOn();
      await flush();
      expect([field()?.placeholder, field()?.value]).toEqual(["Find a task or create one…", "A red wallet"]);
      act(() => paletteOption("New task “A red wallet”…").click());
      expect(rig.intents).toEqual([]);
      await enter();
      expect(rig.intents).toEqual([expect.objectContaining({
        kind: "create", task: expect.objectContaining({ title: "A red wallet", teamId: "team-1" }),
      })]);
    });

    it("picks a destination in All teams and uses that team's roster", async () => {
      stageTeam = null;
      const { rig } = await shown(shownAt(4, 27), boardRig({ intent: async () => ({ kind: "not-sent" }) }));
      const submit = vi.spyOn(rig.access.doors, "intent");
      await cmdK();
      act(() => paletteOption("New task…").click());
      expect(field()?.placeholder).toBe("Put the new task on…");
      expect(document.querySelector(".palette__name")?.textContent).toBe("No team");
      act(() => paletteOption("web").click());
      typeInto(present(field(), "the title"), "Watch the build");
      await enter();
      expect(submit).toHaveBeenCalledWith(expect.anything(), expect.anything(), ["lead"],
        expect.objectContaining({ kind: "create", task: expect.objectContaining({ title: "Watch the build", teamId: "team-2" }) }),
        { life: 4, uid: null });
    });

    it("creates directly on No team without taking the active team's roster", async () => {
      const { rig } = await shown(shownAt(4, 27), boardRig({ intent: async () => ({ kind: "not-sent" }) }));
      const submit = vi.spyOn(rig.access.doors, "intent");
      act(() => present(pickerNamed("Team"), "team filter").click());
      await flush();
      act(() => paletteOption("No team").click());
      await flush();
      await cmdK();
      act(() => paletteOption("New task…").click());
      expect(field()?.placeholder).toBe("Task title…");
      typeInto(present(field(), "the title"), "Plan the release");
      await enter();
      expect(submit).toHaveBeenCalledWith(expect.anything(), expect.anything(), [],
        expect.objectContaining({ kind: "create", task: expect.objectContaining({ title: "Plan the release", assignment: "none" }) }),
        { life: 4, uid: null });
    });

    it("keeps a full draft with only a brief separate from the quick task", async () => {
      const { rig } = await shown(shownAt(4, 27), boardRig({ intent: async () => ({ kind: "not-sent" }) }));
      await press("+ Task");
      const brief = () => present(document.querySelector<HTMLTextAreaElement>(`.tasks__compose textarea[aria-label="${FIELD_WORDS.brief}"]`), "brief");
      typeInto(brief(), "Unfinished notes");
      await cmdK();
      act(() => paletteOption("New task…").click());
      typeInto(present(field(), "the title"), "A separate task");
      await enter();
      expect(rig.intents).toEqual([expect.objectContaining({
        kind: "create", task: expect.objectContaining({ title: "A separate task", body: "" }),
      })]);
      escapeOn();
      await flush();
      escapeOn();
      await flush();
      expect([field(), title()?.value, brief().value]).toEqual([null, "", "Unfinished notes"]);
    });

    it("comes up over the form and leaves it as it is, and does nothing under a window", async () => {
      await shown(shownAt(4, 27));
      await press("+ Task");
      typeInto(present(title(), "the title"), "Half a thought");
      await cmdK();
      expect([field() !== null, title()?.value]).toEqual([true, "Half a thought"]);
      act(() => paletteOption("Go on with the new task").click());
      await flush();
      expect([field(), title()?.value, document.activeElement === title()]).toEqual([null, "Half a thought", true]);
      await press("Discard");
      act(() => present(pickerNamed("Team"), "the team's field").click());
      await flush();
      await cmdK();
      expect(document.querySelectorAll(".palette")).toHaveLength(1);
    });

    it("shows its text in the list, and Escape gives the keyboard back to what opened it", async () => {
      await shown(shownAt(4, 27), boardRig({ search: () => Promise.resolve({ life: 4, version: 27, rev: 1, answer: { hits: [{ id: "task-2", number: false, title: [], snippet: null }], more: false } }) }));
      const opener = button("⌘K");
      act(() => opener.focus());
      act(() => opener.click());
      await flush();
      expect(sections()).toEqual(["This list", "Create"]);
      escapeOn(present(field(), "the field"));
      await flush();
      expect([field(), document.activeElement === opener]).toEqual([null, true]);
      await cmdK();
      typeInto(present(field(), "the field"), "notes");
      await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
      act(() => paletteOption("Show “notes” in the list").click());
      await flush();
      expect(document.querySelector<HTMLInputElement>(".tasks__search")?.value).toBe("notes");
      await act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
      expect([...document.querySelectorAll(".tasks__list .tasks__row-id")].map((id) => id.textContent)).toEqual(["task-2"]);
    });

    it("writes a value named whole to the open task by Enter, before the search is asked, and none with no task open", async () => {
      focus = on("task-2");
      const { rig } = await shown(shownAt(4, 27));
      await cmdK();
      typeInto(present(field(), "the field"), "done");
      await enter();
      expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [{ kind: "status", to: "done" }] }]);
      expect([field(), card()]).toEqual([null, "Task task-2"]);
      escapeOn();
      await flush();
      expect(card()).toBeNull();
      await cmdK();
      typeInto(present(field(), "the field"), "review");
      await enter();
      expect([rig.intents.length, field() !== null]).toEqual([1, true]);
    });

    it("steps into a field's window and back to its text; Escape there closes both, and the card stays", async () => {
      focus = on("task-2");
      const { rig } = await shown(shownAt(4, 27));
      const backspace = async () => {
        act(() => void present(field(), "the field").dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true, cancelable: true })));
        await flush();
      };
      const crumbs = () => [...document.querySelectorAll(".palette__crumb")].map((one) => one.textContent);
      await cmdK();
      typeInto(present(field(), "the field"), "pri");
      act(() => paletteOption("Priority…").click());
      await flush();
      expect(crumbs()).toEqual(["task-2", "Priority"]);
      typeInto(present(field(), "the field"), "lo");
      await backspace();
      expect(crumbs()).toEqual(["task-2", "Priority"]);
      typeInto(present(field(), "the field"), "");
      await backspace();
      expect([crumbs(), field()?.value]).toEqual([[], "pri"]);
      // With nothing typed the acts stand under the recent tasks: Tab leads
      // back to the one left, not to the first row.
      typeInto(present(field(), "the field"), "");
      act(() => paletteOption("Priority…").click());
      await flush();
      act(() => void present(field(), "the field").dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true })));
      await flush();
      expect([crumbs(), document.querySelector(".palette__item--active .palette__name")?.textContent]).toEqual([[], "Priority…"]);
      act(() => paletteOption("Priority…").click());
      await flush();
      escapeOn(present(field(), "the field"));
      await flush();
      expect([field(), card(), rig.intents]).toEqual([null, "Task task-2", []]);
    });

    describe("on a task found and not opened", () => {
      const key = async (name: string, metaKey = false) => {
        act(() => void present(field(), "the field").dispatchEvent(new KeyboardEvent("keydown", { key: name, metaKey, bubbles: true, cancelable: true })));
        await flush();
      };
      const crumbs = () => [...document.querySelectorAll(".palette__crumb")].map((one) => one.textContent);
      const names = () => [...document.querySelectorAll(".palette__item .palette__name")].map((one) => one.textContent);
      const find = async (text: string) => {
        await cmdK();
        typeInto(present(field(), "the field"), text);
        await key("Enter", true);
      };

      const activeName = () => document.querySelector(".palette__item--active .palette__name")?.textContent;
      const waitSearch = () => act(() => new Promise((resolve) => setTimeout(resolve, SEARCH_DELAY_MS + 20)));
      const secondPage = async (text: string) => {
        focus = on("task-2");
        const rig = boardRig({
          paletteSearch: async (_project, _text, _teams, range) => {
            const head = viewAt(4, 27, range?.start ? "task-6" : "task-9").head;
            return { life: 4, version: 28, rev: 1, answer: {
              hits: [{ id: head.id, uid: head.uid, number: false, title: [], snippet: null }],
              more: !range?.start, next: range?.start ? undefined : 65,
            } };
          },
        });
        const { publish } = await shown(shownAt(4, 27), rig);
        await cmdK();
        typeInto(present(field(), "the field"), text);
        await waitSearch();
        const first = activeName();
        act(() => paletteOption("More tasks…").click());
        await waitSearch();
        expect(activeName()).toBe(viewAt(4, 27, "task-6").head.title);
        return { rig, publish, first };
      };

      it("does not retarget Enter to a priority change when a board update invalidates a later page", async () => {
        const { rig, publish, first } = await secondPage("high");
        expect(first).toBe("Priority: High");
        publish({ kind: "board", project: "ws-1", life: 4, version: 28, stage: { kind: "ready", board: heldAt(4, 27).snapshot } });
        await enter();
        await waitSearch();
        expect(names()).toContain("Priority: High");
        expect(activeName()).toBeUndefined();
        await enter();
        expect(rig.intents).toEqual([]);
        expect(card()).toBe("Task task-2");
      });

      it("restores the task and page after leaving the team picker", async () => {
        await secondPage("task-");
        await key("Enter", true);
        act(() => paletteOption("Change team").click());
        await flush();
        await key("Tab");
        expect(crumbs()).toEqual(["task-6"]);
        escapeOn();
        await waitSearch();
        expect(names()).toContain("Previous tasks");
        expect(activeName()).toBe(viewAt(4, 27, "task-6").head.title);
      });

      it("changes it with its own team's roles, and leads back step by step to the search", async () => {
        focus = on("task-2");
        const asked: string[][] = [];
        const { rig } = await shown(
          shownAt(4, 27),
          boardRig({
            intent: (_source, _asker, roster) => {
              asked.push(roster);
              return Promise.resolve(appliedAs(null));
            },
          }),
        );
        await find("6");
        expect([crumbs(), card()]).toEqual([["task-6"], "Task task-2"]);
        act(() => paletteOption("Assignee…").click());
        await flush();
        expect(crumbs()).toEqual(["task-6", "Assignee"]);
        // web has a lead alone; impl-1 and impl-2 are of the team on screen.
        expect(names().filter((name) => name?.startsWith("impl-"))).toEqual([]);
        await key("Enter", true);
        expect([crumbs(), document.querySelector(".palette__item--active .palette__name")?.textContent]).toEqual([["task-6"], "Assignee…"]);
        await key("Enter", true);
        expect([crumbs(), field()?.value]).toEqual([[], "6"]);
        await key("Enter", true);
        act(() => paletteOption("Assignee…").click());
        await flush();
        act(() => paletteOption("lead").click());
        await flush();
        expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-6", changes: [{ kind: "assign", assignee: "lead" }] }]);
        expect([asked, field(), card()]).toEqual([[["lead"]], null, "Task task-2"]);
      });

      it("cycles the tracker task and field through Go to and unwinds by Escape", async () => {
        focus = on("task-2");
        await shown(shownAt(4, 27));
        await find("6");
        await key("Tab");
        expect([field()?.getAttribute("aria-label"), field()?.value]).toEqual(["Go to", "6"]);
        await key("Tab");
        expect(crumbs()).toEqual(["task-6"]);
        act(() => paletteOption("Assignee…").click());
        await flush();
        await key("Tab");
        await key("Tab");
        expect(crumbs()).toEqual(["task-6", "Assignee"]);
        await key("Escape");
        expect(crumbs()).toEqual(["task-6"]);
        await key("Escape");
        expect([crumbs(), field()?.value]).toEqual([[], "6"]);
      });

      it("keeps Go to open when a task in the other section is reassigned", async () => {
        focus = on("task-2");
        const { publish } = await shown(shownAt(4, 27));
        await find("6");
        await key("Tab");
        typeInto(present(field(), "the field"), "api");
        publish(shownWith(4, 27, (tasks) => tasks.map((task) => task.head.id === "task-6"
          ? { ...task, head: { ...task.head, teamId: "team-1", assignmentV: task.head.assignmentV + 1 } }
          : task)));
        await flush();
        expect([field()?.getAttribute("aria-label"), field()?.value]).toEqual(["Go to", "api"]);
      });

      it("links it with the open one", async () => {
        focus = on("task-2");
        const rig = boardRig({
          task: (project, id, read) =>
            read.kind === "links"
              ? Promise.resolve({ life: 4, version: 27, rev: null, answer: { kind: "links", links: { canAddDependant: true, chainStarts: [] } } })
              : read.kind === "candidates"
                ? Promise.resolve({ life: 4, version: 27, rev: null, answer: { kind: "candidates", candidates: { offered: id === "task-9" ? ["task-2"] : [], refused: [] } } })
                : exampleDetails(rig.feed, project, id),
        });
        await shown(shownAt(4, 27), rig);
        await find("9");
        expect(sections()).toContain("With the open task-2");
        act(() => paletteOption("It waits on task-2").click());
        await flush();
        expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-9", changes: [{ kind: "addBlocker", id: "task-2" }] }]);
        expect([field(), card()]).toEqual([null, "Task task-2"]);
      });

      it("hands it to another team, the open card staying: a refusal is said in the confirm", async () => {
        focus = on("task-2");
        const answers: Asked[] = [{ kind: "refused", refusal: { kind: "self-blocker" } }, appliedAs(null)];
        await shown(shownAt(4, 27), boardRig({ intent: () => Promise.resolve(present(answers.shift(), "an answer")) }));
        await find("6");
        act(() => paletteOption("Change team").click());
        await flush();
        act(() => paletteOption("api").click());
        await flush();
        const confirm = () => document.querySelector<HTMLElement>(".confirm");
        const go = () => present([...present(confirm(), "the confirm").querySelectorAll<HTMLButtonElement>("button")].find((one) => one.textContent === "Assign"), "the confirm's Assign");
        act(() => go().click());
        await flush();
        expect(confirm()?.textContent).toContain("A task cannot block itself");
        act(() => go().click());
        await flush();
        expect([confirm(), card()]).toEqual([null, "Task task-2"]);
      });
    });

    it("keeps a task that stayed open for a second, not one passed over", async () => {
      vi.useFakeTimers();
      onTestFinished(() => void vi.useRealTimers());
      focus = on("task-2");
      const { render } = await shown(shownAt(4, 27));
      const go = (id: string, ms: number) => {
        focus = on(id);
        render();
        act(() => void vi.advanceTimersByTime(ms));
      };
      go("task-2", 900);
      go("task-4", 900);
      go("task-9", 1000);
      go("task-1", 1000);
      go("task-9", 1000);
      expect(deckView.recentTasks).toEqual(["uid-date", "uid-plan"]);
      await cmdK();
      expect([...document.querySelectorAll(".palette__key")].map((key) => key.textContent)).toEqual(["task-1"]);
    });
  });

  describe("the new task being written", () => {
    const form = () => document.querySelector<HTMLElement>('aside[aria-label="New task"]');
    const field = (name: string) => present(form()?.querySelector<HTMLTextAreaElement>(`textarea[aria-label="${name}"]`), `the ${name} field`);
    const typed = () => (form() ? [field("Title").value, field("Brief").value] : null);
    const parent = () => pickerNamed("Parent", present(form(), "the form"))?.querySelector(".dropdown__label")?.textContent;
    const card = () => document.querySelector(".tasks__detail:not(.tasks__compose)")?.getAttribute("aria-label") ?? null;
    const said = () => [...present(form(), "the form").querySelectorAll(".tasks__muted")].map((line) => line.textContent);
    const underIt = async () => {
      act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })));
      await flush();
      act(() => paletteOption("New task under this one…").click());
      await flush();
    };
    beforeEach(() => pinListViewport("palette__list", 1200, 640, 34));
    const write = async () => {
      typeInto(field("Title"), "Fix the index");
      typeInto(field("Brief"), "All of it");
      await flush();
    };
    const cmdEnter = (target: EventTarget, init: KeyboardEventInit = {}) =>
      act(() => void target.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", metaKey: true, bubbles: true, cancelable: true, ...init })));
    const WRITTEN = ["Fix the index", "All of it"];
    const made = (life: number, version: number) => ({ intent: () => Promise.resolve(appliedAs("task-9", viewAt(life, version, "task-1"))) });

    it("is there again after Escape, a row, + Task and closing Tasks, with the card the form was opened over given back", async () => {
      focus = on("task-6");
      const { rig } = await shown(shownAt(3, 5));
      await underIt();
      expect(parent()).toBe("task-6 · Ship the docs");
      await write();
      escapeOn();
      await flush();
      expect([typed(), card()]).toEqual([null, "Task task-6"]);
      await press("+ Task");
      expect(typed()).toEqual(WRITTEN);
      await press("+ Task");
      expect([typed(), card()]).toEqual([null, "Task task-6"]);
      await press("+ Task");
      act(() => present(document.querySelector<HTMLButtonElement>(".tasks__row-open"), "a row").click());
      await flush();
      expect(typed()).toBeNull();
      await press("+ Task");
      expect(typed()).toEqual(WRITTEN);
      // Tasks closed and opened again.
      act(() => root.render(null));
      focus = null;
      mount(rig)();
      await flush();
      expect(typed()).toBeNull();
      await press("+ Task");
      expect(typed()).toEqual(WRITTEN);
    });

    it("is its project's: another shows none, and it is there on the way back", async () => {
      const { render } = await shown(shownAt(1, 9));
      await press("+ Task");
      await write();
      const [first] = teamedProjects();
      render({ ...first, id: "ws-3" });
      await flush();
      expect(typed()).toBeNull();
      render(first);
      await flush();
      await press("+ Task");
      expect(typed()).toEqual(WRITTEN);
    });

    it("goes under the task it is asked for, while it has no title, with the rest as it was", async () => {
      const { render } = await shown(shownAt(3, 5));
      await press("+ Task");
      typeInto(field("Brief"), "All of it");
      await flush();
      expect(parent()).toBe("No parent");
      escapeOn();
      focus = on("task-6");
      render();
      await flush();
      await underIt();
      expect([typed(), parent()]).toEqual([["", "All of it"], "task-6 · Ship the docs"]);
    });

    it("stays when the form is put away by its ×, which says so, and gives the card back", async () => {
      focus = on("task-6");
      await shown(shownAt(3, 5));
      await underIt();
      await write();
      await press("Close");
      expect([typed(), card()]).toEqual([null, "Task task-6"]);
      await press("+ Task");
      expect(typed()).toEqual(WRITTEN);
    });

    it("goes with Discard, which gives the card back", async () => {
      focus = on("task-6");
      await shown(shownAt(3, 5));
      await underIt();
      await write();
      await press("Discard");
      expect([typed(), card()]).toEqual([null, "Task task-6"]);
      await press("+ Task");
      expect([typed(), parent()]).toEqual([["", ""], "No parent"]);
    });

    it("goes with Create: under a task its card is back, and the next form is empty", async () => {
      focus = on("task-6");
      await shown(shownAt(3, 5), boardRig(made(3, 5)));
      await underIt();
      await write();
      await press("Create task");
      expect([typed(), card()]).toEqual([null, "Task task-6"]);
      await press("+ Task");
      expect(typed()).toEqual(["", ""]);
    });

    it("stays when its parent takes no new work any more, says so, and is made under none", async () => {
      focus = on("task-6");
      const rig = boardRig();
      const { publish } = await shown(shownAt(3, 5), rig);
      await underIt();
      await write();
      const shut = shownAt(3, 5);
      if (shut.kind !== "board" || shut.stage.kind !== "ready") throw new Error("a ready board");
      const { board } = shut.stage;
      const tasks = board.tasks.map((task) => ({ ...task, facts: { ...task.facts, admitsWork: false } }));
      publish({ ...shut, stage: { ...shut.stage, board: { ...board, tasks } } });
      await flush();
      expect(typed()).toEqual(WRITTEN);
      expect(said()).toContain("task-6 takes no new work any more");
      await press("Create task");
      expect(lastOf(rig.intents)).toMatchObject({ kind: "create", task: { title: "Fix the index" } });
      expect(lastOf(rig.intents)).not.toHaveProperty("task.parent");
    });

    it("keeps what is typed after Create was pressed, and the form with it", async () => {
      const held = heldIntent(appliedAs("task-9", viewAt(1, 9, "task-1")));
      await shown(shownAt(1, 9), boardRig({ intent: held.intent }));
      await press("+ Task");
      await write();
      await press("Create task");
      typeInto(field("Title"), "The next one");
      held.release();
      await flush();
      await flush();
      expect([typed(), focus]).toEqual([["The next one", ""], null]);
    });

    it("opens no task for an answer that comes once the form was left", async () => {
      const held = heldIntent(appliedAs("task-9", viewAt(1, 9, "task-1")));
      const { rig } = await shown(shownAt(1, 9), boardRig({ intent: held.intent }));
      await press("+ Task");
      await write();
      await press("Create task");
      act(() => root.render(null));
      mount(rig)();
      held.release();
      await flush();
      await flush();
      expect(focus).toBeNull();
      await press("+ Task");
      expect(typed()).toEqual(["", ""]);
    });

    it("is sent once, though Tasks was closed and opened again before the answer", async () => {
      const held = heldIntent({ kind: "refused", refusal: { kind: "not-on-team" } });
      const rig = boardRig({ intent: held.intent });
      await shown(shownAt(1, 9), rig);
      await press("+ Task");
      await write();
      await press("Create task");
      act(() => root.render(null));
      mount(rig)();
      await flush();
      await press("+ Task");
      expect([typed(), button("Create task").disabled]).toEqual([WRITTEN, true]);
      cmdEnter(field("Title"));
      expect(rig.intents).toHaveLength(1);
      held.release();
      await flush();
      await flush();
      expect(button("Create task").disabled).toBe(false);
    });

    it("is made by ⌘Enter from any field, once for two presses, and not by an input method's Enter nor under a window", async () => {
      const held = heldIntent({ kind: "refused", refusal: { kind: "not-on-team" } });
      const rig = boardRig({
        intent: held.intent,
        // As the board measures: no task without a title.
        measure: (field, text) => Promise.resolve({ kept: text.length, cap: 120, problem: field === "title" && text === "" ? { kind: "blank", field } : null }),
      });
      await shown(shownAt(1, 9), rig);
      await press("+ Task");
      cmdEnter(field("Title"));
      expect(rig.intents).toEqual([]);
      await write();
      cmdEnter(field("Title"), { isComposing: true });
      act(() => present(pickerNamed("Assignee", present(form(), "the form")), "the assignee").click());
      await flush();
      cmdEnter(present(document.querySelector(".palette__field"), "the palette's field"));
      await flush();
      expect(rig.intents).toEqual([]);
      if (document.querySelector(".palette")) escapeOn(present(document.querySelector(".palette__field"), "the palette's field"));
      await flush();
      cmdEnter(field("Brief"));
      cmdEnter(field("Brief"));
      expect(rig.intents).toHaveLength(1);
      held.release();
      await flush();
      await flush();
      expect(typed()).toEqual(WRITTEN);
    });

    it("has a title of one line: Enter adds none", async () => {
      await shown(shownAt(1, 9));
      await press("+ Task");
      const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
      act(() => void field("Title").dispatchEvent(enter));
      expect(enter.defaultPrevented).toBe(true);
    });
  });

  it("the form can be put away three ways — Discard, + Task again, Escape — and Escape does not take the dialog with it", async () => {
    const onClose = vi.fn();
    await shown(shownAt(1, 5), boardRig(), teamedProjects()[0], false, onClose);
    const formOpen = () => document.querySelector('aside[aria-label="New task"]') !== null;
    act(() => button("+ Task").click());
    await flush();
    expect(formOpen()).toBe(true);
    act(() => button("+ Task").click());
    await flush();
    expect(formOpen()).toBe(false);
    act(() => button("+ Task").click());
    await flush();
    act(() => button("Discard").click());
    await flush();
    expect(formOpen()).toBe(false);
    act(() => button("+ Task").click());
    await flush();
    act(() => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();
    expect(formOpen()).toBe(false);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("an open task is put away by Close, by pressing its card again, or by Escape — which does not take the dialog", async () => {
    const onClose = vi.fn();
    await shown(shownAt(1, 5), boardRig(), teamedProjects()[0], false, onClose);
    const panel = () => document.querySelector('aside[aria-label="Task task-1"]');
    act(() => rowOpens()[0].click());
    await flush();
    expect(panel()).not.toBeNull();
    act(() => button("Close").click());
    await flush();
    expect(panel()).toBeNull();
    act(() => rowOpens()[0].click());
    await flush();
    act(() => rowOpens()[0].click());
    await flush();
    expect(panel()).toBeNull();
    act(() => rowOpens()[0].click());
    await flush();
    act(() => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();
    expect(panel()).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("the list mounts the rows in view, not its whole pile — and its heading still counts them all", async () => {
    // Task-1's view at 1@5 under 200 keys: its facts are the machine's, its
    // title the only field set by hand.
    const one = viewAt(1, 5, "task-1");
    const pile = Array.from({ length: 200 }, (_, i): TaskView => ({ ...one, head: { ...one.head, uid: `uid-pile-${i}`, id: `task-${100 + i}`, title: `Task ${i}` } }));
    const of200 = shownWith(1, 5, () => pile);
    if (of200.kind !== "board" || of200.stage.kind !== "ready") throw new Error("a ready board");
    const { teams } = of200.stage.board;
    const api = present(teams["team-1"], "api's facts");
    await shown({ ...of200, stage: { ...of200.stage, board: { ...of200.stage.board, teams: { ...teams, "team-1": { ...api, counts: { ...api.counts, todo: 200 } } } } } });
    expect(groupHeading("To do").querySelector(".tasks__group-count")?.textContent).toBe("200");
    const drawn = document.querySelectorAll(".tasks__list .tasks__row").length;
    expect(drawn).toBeGreaterThan(0);
    expect(drawn).toBeLessThan(40);
  });

  it("lets every age in the card say its exact date: its line of facts, a comment and the activity", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 11));
    act(() => button("Activity").click());
    await flush();
    for (const place of [".tasks__detail-meta", ".tasks__comment-who", ".tasks__log-age"]) {
      const age = present(document.querySelector(`${place} [role="img"]`), `the age in ${place}`);
      expect(age.getAttribute("aria-label"), place).toMatch(/^.+, [A-Z][a-z]{2} \d{1,2}, \d{2}:\d{2}$/);
    }
  });

  it("draws a long thread a window at a time, the comment field under it whole", async () => {
    // A card shorter than its thread: 300 comments, a few in view.
    const restoreShort = pinListViewport("tasks__detail-body", 400, 440, 40);
    onTestFinished(restoreShort);
    const rig = boardRig({
      task: async (project, id, read) => {
        const answered = await exampleDetails(rig.feed, project, id);
        if (read.kind !== "details" || answered.answer.kind !== "details") return answered;
        const comments = Array.from({ length: 300 }, (_, i) => ({ n: i + 1, at: 1_000 + i, from: "lead", body: `note ${i + 1}` }));
        return { ...answered, answer: { kind: "details", task: { ...answered.answer.task, comments } } };
      },
    });
    focus = on("task-1");
    await shown(shownAt(1, 9), rig);
    const drawn = document.querySelectorAll(".tasks__detail-body .tasks__comment").length;
    expect(drawn).toBeGreaterThan(0);
    expect(drawn).toBeLessThan(60);
    // A reader reaches the comments by their heading.
    expect(document.querySelector(".tasks__detail-body h4")?.textContent).toBe("Comments");
    // The field is not a row: it stands under the list, whatever is in view.
    const field = document.querySelector(".tasks__detail-composer textarea");
    expect(field).not.toBeNull();
    expect(present(field, "field").closest(".tasks__detail-body")).toBeNull();
  });

  /** The card over a task whose brief and one comment say `body` and `said`. */
  async function shownSaying(body: string, said: string, log?: () => LogChange[]) {
    const rig = boardRig({
      task: async (project, id, read) => {
        const answered = await exampleDetails(rig.feed, project, id);
        if (read.kind !== "details" || answered.answer.kind !== "details") return answered;
        const comments = [{ n: 1, at: 1_000, from: "lead", body: said }];
        const { task } = answered.answer;
        return { ...answered, answer: { kind: "details", task: { ...task, body, comments, log: log?.() ?? task.log } } };
      },
    });
    focus = on("task-1");
    const { publish } = await shown(shownAt(1, 9), rig);
    return {
      publish,
      brief: present(document.querySelector(".tasks__body"), "the brief"),
      comment: present(document.querySelector(".tasks__comment-body"), "the comment"),
    };
  }

  it("uses the message image policy for Markdown in briefs and comments", async () => {
    const { brief, comment } = await shownSaying(
      "## Done when\n\n- `pnpm test` passes\n\none line\nanother\n\n![plan](https://a.dev/plan.png)",
      "[![build](https://a.dev/badge.svg)](https://a.dev/ci)",
    );
    expect(brief.querySelector("h2")?.textContent).toBe("Done when");
    expect(brief.querySelector("li code")?.textContent).toBe("pnpm test");
    expect(brief.querySelector("p")?.textContent).toBe("one line\nanother");

    for (const message of [brief, comment]) {
      expect(message.querySelector("img")).toBeNull();
      act(() => present(message.querySelector("a"), "the image link").click());
    }
    expect(onOpenUrl.mock.calls).toEqual([["https://a.dev/plan.png"], ["https://a.dev/ci"]]);
  });

  it("keeps what is changed most apart from the other properties, and an epic's tasks between them", async () => {
    // The last life: the epic task-1, with tasks under it.
    focus = on("task-1");
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version));
    const names = (list: string) => [...document.querySelectorAll(`${list} dt`)].map((name) => name.textContent);
    expect(names(".tasks__keys")).toEqual(["Status", "Assignee", "Priority"]);
    expect(names(".tasks__props")).toEqual(expect.arrayContaining(["Labels", "Artifacts"]));
    expect(names(".tasks__props")).not.toEqual(expect.arrayContaining(["Status"]));
    // Narrow, they stand under the brief.
    const parts = [...present(document.querySelector(".tasks__card-story"), "the brief's row").children].map((part) => part.className);
    expect(parts).toEqual(["tasks__detail-main", "tasks__props"]);
    // The links stand between them, each line a row of the card.
    const rows = [...document.querySelectorAll<HTMLElement>(".tasks__detail-body [data-row]")].map((row) => row.dataset.row);
    expect(rows.slice(0, 6)).toEqual(["keys", "links", "links:progress", "links:subtasks:task-9", "links:subtasks:task-2", "story"]);
  });

  /** Whether the card is drawn for the room it has, and the properties in
   * its status's row and in its brief's. */
  const laid = () => [document.querySelector(".tasks__detail--roomy") !== null, ...["keys", "story"].map((row) => [...document.querySelectorAll(`[data-row="${row}"] dt`)].map((name) => name.textContent))];
  const NARROW = [false, ["Status", "Assignee", "Priority"], ["Labels", "Artifacts"]];
  const ROOMY = [true, ["Status", "Assignee", "Priority", "Labels", "Artifacts"], []];
  /** The card's width is told by the test alone, as the browser tells it
   * while it eases. */
  const cardMeasured = () => {
    let heard: (width: number) => void = () => {};
    const Installed = globalThis.ResizeObserver;
    globalThis.ResizeObserver = class extends Installed {
      constructor(private readonly tell: ResizeObserverCallback) {
        super(tell);
      }
      observe(target: Element) {
        if (!target.matches(".tasks__detail")) return super.observe(target);
        heard = (width) => this.tell([{ target, contentRect: new DOMRect(0, 0, width, 0), borderBoxSize: [], contentBoxSize: [], devicePixelContentBoxSize: [] }], this);
      }
    };
    onTestFinished(() => void (globalThis.ResizeObserver = Installed));
    return (width: number) => act(() => heard(width));
  };

  it("moves the other properties to the status once the card itself has room, and back, whatever Expand says", async () => {
    const measured = cardMeasured();
    focus = on("task-1");
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version));
    expect(laid()).toEqual(NARROW);
    await press("Expand");
    measured(500);
    expect(laid()).toEqual(NARROW);
    restoreCard();
    restoreCard = pinListViewport("tasks__detail-body", 4000, 440, 90);
    measured(1200);
    expect(laid()).toEqual(ROOMY);
    // The status's row is taller with them, and the links are under it at once.
    expect(document.querySelector<HTMLElement>('[data-row="links"]')?.closest<HTMLElement>("[data-index]")?.style.transform).toBe("translateY(90px)");
    // Beside the three, which an agent's state keeps from wrapping.
    expect(document.querySelector(".tasks__keys .tasks__prop")).toBeNull();
    await press("Expand");
    expect(laid()).toEqual(ROOMY);
    measured(438);
    expect(laid()).toEqual(NARROW);
  });

  it("lays a task opened on a wide card out for its room at once, before the card is measured", async () => {
    cardMeasured();
    const rig = boardRig();
    rig.access.memory.leftPlace("ws-1").keep({ shown: { kind: "team", id: "team-1" }, teamId: "team-1", taskId: "task-4", wide: true, query: NO_QUERY });
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version), rig);
    expect(laid()).toEqual(ROOMY);
  });

  it("makes a door of a task named in a brief or a comment, and draws it anew with the board, parsing nothing again", async () => {
    const found = vi.spyOn(TASK_REFS, "keysIn");
    onTestFinished(() => found.mockRestore());
    const { publish } = await shownSaying("After task-2, not task-1 or task-999.", "Waits on `task-2`, see task-2");
    const doors = (box: string) => [...document.querySelectorAll<HTMLButtonElement>(`${box} .tasks__ref`)];
    // The open task's own key and one the board does not hold stay words.
    expect(doors(".tasks__body").map((door) => door.textContent)).toEqual(["task-2"]);
    expect(document.querySelector(".tasks__body")?.textContent).toBe("After task-2, not task-1 or task-999.");
    expect(doors(".tasks__comment-body")).toHaveLength(1);

    const door = () => present(doors(".tasks__body")[0], "the key in the brief");
    // A picture, left out when the text is copied.
    expect(door().querySelector(".tasks__ref-ring")?.classList.contains("kd-inert")).toBe(true);
    const label = door().getAttribute("aria-label");
    expect(label).toMatch(/^task-2 · /);
    const parsed = found.mock.calls.length;
    expect(parsed).toBeGreaterThan(0);
    publish(shownWith(1, 9, (tasks) => tasks.map((task) => (task.head.id === "task-2" ? { ...task, head: { ...task.head, status: "cancelled" } } : task))));
    expect(door().getAttribute("aria-label")).toMatch(/^task-2 · Cancelled · /);
    expect(door().getAttribute("aria-label")).not.toBe(label);
    expect(found.mock.calls.length).toBe(parsed);

    act(() => door().click());
    expect(focus).toEqual(on("task-2"));
  });

  it("folds a run of edits into one line, opened by a press and still open as it grows", async () => {
    const edit = (at: number): LogChange => ({ at, by: { kind: "role", address: "lead" }, change: { kind: "title", was: `t${at}`, now: "x" } });
    let log = [edit(2_000), edit(3_000), edit(4_000)];
    const { publish } = await shownSaying("Brief", "Said", () => log);
    await press("Activity");
    const run = () => present(document.querySelector<HTMLButtonElement>(".tasks__log-open"), "the run's line");
    const held = () => document.querySelectorAll(".tasks__log--held").length;
    expect([run().textContent, run().getAttribute("aria-expanded"), held()]).toEqual(["made 3 changes", "false", 0]);
    await press("made 3 changes");
    expect([run().getAttribute("aria-expanded"), held()]).toEqual(["true", 3]);

    log = [...log, edit(5_000)];
    // A board the details do not stand at: they are read again.
    publish(shownAt(1, 10));
    await flush();
    await flush();
    expect([run().textContent, run().getAttribute("aria-expanded"), held()]).toEqual(["made 4 changes", "true", 4]);
    await press("made 4 changes");
    expect(held()).toBe(0);
  });

  it("opens what an edit did to the brief under its line, the version it replaced beside it, and folds it again", async () => {
    const compared = vi.spyOn(Intl.Segmenter.prototype, "segment");
    onTestFinished(() => compared.mockRestore());
    await shownSaying("Two pages.", "Said", () => [{ at: 2_000, by: { kind: "role", address: "lead" }, change: { kind: "body", versions: { was: 1, now: 2 } } }]);
    await press("Activity");
    const open = () => button("edited the brief (v1 → v2)").getAttribute("aria-expanded");
    const under = () => document.querySelector(".tasks__log-brief .tasks__brief-was");
    expect([open(), under(), compared.mock.calls.length]).toEqual(["false", null, 0]);
    await press("edited the brief (v1 → v2)");
    expect([open(), under()?.querySelector("ins")?.textContent]).toEqual(["true", "Two pages."]);
    // Its two texts, once: neither a comment typed nor the other face asks again.
    expect(compared).toHaveBeenCalledTimes(2);
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field"), "On it");
    await flush();
    await press("v1");
    expect(under()?.textContent).toBe("v1 had no brief");
    await press("Changes");
    expect(under()?.querySelector("ins")?.textContent).toBe("Two pages.");
    expect(compared).toHaveBeenCalledTimes(2);
    await press("edited the brief (v1 → v2)");
    expect(under()).toBeNull();
  });

  it("does not draw the texts in view again as a comment is typed", async () => {
    const drawn = vi.spyOn(TASK_REFS, "keysIn");
    onTestFinished(() => drawn.mockRestore());
    const { comment } = await shownSaying("See `x` here", "A comment\n\n```\nlet y = 2;\n```");
    const before = drawn.mock.calls.length;
    expect(before).toBeGreaterThan(0);
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field"), "On it");
    await flush();
    expect(drawn.mock.calls.length).toBe(before);
    await act(async () => present(comment.querySelector("button"), "the code copy button").click());
    expect(writeText).toHaveBeenLastCalledWith("let y = 2;");
  });

  describe("where the open card stands in its thread", () => {
    const FOOT = 400;
    const card = () => present(document.querySelector<HTMLElement>(".tasks__detail-body"), "the open card's list");
    const scrollCard = (top: number) =>
      act(() => {
        card().scrollTop = top;
        card().dispatchEvent(new Event("scroll"));
      });
    /** What a browser does after a jump, and happy-dom does not: says the
     * list was scrolled, and again as the rows it draws there move it. */
    const jumped = () => {
      let from: number;
      do {
        from = card().scrollTop;
        scrollCard(from);
      } while (card().scrollTop !== from);
    };
    const atFoot = () => card().scrollHeight - FOOT;
    /** Down to the foot as a person gets there: rows are measured as they
     * are drawn, and the foot moves until the last of them are. */
    const scrollToFoot = () => {
      while (card().scrollTop !== atFoot()) scrollCard(atFoot());
    };

    /** A rig whose details answers wait until let go, each with a thread of
     * `said` comments, the last of them by `last`, and the last hand-in it
     * is given; the card is shorter than
     * such a thread. */
    function lateThreads(first?: () => string) {
      onTestFinished(pinListViewport("tasks__detail-body", FOOT, 440, 40));
      const thread: { said: number; last: string; handIn: HandIn | null } = { said: 60, last: "lead", handIn: null };
      let waiting: (() => void)[] = [];
      const rig = boardRig({
        task: async (project, id, read) => {
          if (read.kind !== "details") return new Promise(() => {});
          await new Promise<void>((resolve) => waiting.push(resolve));
          const answered = await exampleDetails(rig.feed, project, id);
          if (answered.answer.kind !== "details") return answered;
          const comments = Array.from({ length: thread.said }, (_, i) => ({
            n: i + 1, at: 1_000 + i, from: i + 1 === thread.said ? thread.last : "lead",
            body: i === 0 && first ? first() : `note ${i + 1}`,
          }));
          return { ...answered, answer: { kind: "details", task: { ...answered.answer.task, comments, handIn: thread.handIn } } };
        },
      });
      const answer = async () => {
        const asked = waiting;
        waiting = [];
        expect(asked.length).toBeGreaterThan(0);
        for (const letGo of asked) letGo();
        await flush();
        await flush();
      };
      return { rig, thread, answer };
    }

    it("remembers a long comment across virtual rows only for this card and this text", async () => {
      const parsed = vi.spyOn(TASK_REFS, "keysIn");
      onTestFinished(() => parsed.mockRestore());
      let first = "line\n".repeat(200) + "**last**";
      const { rig, answer } = lateThreads(() => first);
      focus = on("task-2");
      const { publish } = await shown(shownAt(1, 9), rig);
      await answer();
      const comment = () => present(card().querySelector(".tasks__comment-body"), "first comment");
      const toggle = () => act(() => present(comment().querySelector("button"), "disclosure").click());
      expect(comment().querySelector("strong")).toBeNull();
      toggle();
      const original = comment();
      expect(original.querySelector("strong")?.textContent).toBe("last");
      scrollToFoot();
      expect(original.isConnected).toBe(false);
      scrollCard(0);
      expect(comment().querySelector("strong")?.textContent).toBe("last");
      const before = parsed.mock.calls.length;
      typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "reply"), "typing");
      await flush();
      expect(parsed.mock.calls.length).toBe(before);
      toggle();
      scrollToFoot();
      scrollCard(0);
      expect(comment().querySelector("strong")).toBeNull();
      toggle();
      first = first.replace("last", "next");
      publish(shownAt(1, 10));
      await flush();
      await answer();
      expect(comment().querySelector("strong")).toBeNull();
      toggle();
      expect(comment().querySelector("strong")?.textContent).toBe("next");
      act(() => present(document.querySelector<HTMLButtonElement>(".tasks__link-row .tasks__link-open"), "the blocker's row").click());
      await flush();
      await answer();
      expect(focus).toEqual(on("task-1"));
      expect(comment().querySelector("strong")).toBeNull();
    });

    it("stands at its start when the thread is read after it opened, and says it is loading until then", async () => {
      const { rig, answer } = lateThreads();
      focus = on("task-2");
      await shown(shownAt(1, 9), rig);
      expect(card().textContent).toContain("Loading…");
      expect(document.querySelector(".tasks__detail-body h4")).toBeNull();
      await answer();
      expect(card().textContent).not.toContain("Loading…");
      expect(document.querySelector(".tasks__detail-body h4")?.textContent).toBe("Comments");
      expect(atFoot()).toBeGreaterThan(0);
      expect(card().scrollTop).toBe(0);

      // Another task opened from its row: its start too.
      act(() => present(document.querySelector<HTMLButtonElement>(".tasks__link-row .tasks__link-open"), "the blocker's row").click());
      await flush();
      expect(focus).toEqual(on("task-1"));
      expect(card().textContent).toContain("Loading…");
      await answer();
      expect(atFoot()).toBeGreaterThan(0);
      expect(card().scrollTop).toBe(0);
    });

    it.each([
      ["keeps the foot in sight for a new comment", scrollToFoot, true],
      ["moves nothing for a new comment while the person reads above it", () => scrollCard(80), false],
    ])("%s — and nothing says loading while the details are asked again", async (_, stand, follows) => {
      const { rig, thread, answer } = lateThreads();
      focus = on("task-1");
      const { publish } = await shown(shownAt(1, 9), rig);
      await answer();
      stand();
      const from = card().scrollTop;
      // The board shown whole again, a version on: the details are asked again.
      thread.said = 61;
      publish(shownAt(1, 10));
      await flush();
      expect(document.body.textContent).not.toContain("Loading…");
      expect(card().scrollTop).toBe(from);
      const before = atFoot();
      await answer();
      expect(atFoot()).toBeGreaterThan(before);
      expect(card().scrollTop).toBe(follows ? atFoot() : from);
    });

    /** A comment by `last` lands while the person reads the card's start. */
    async function saidBelow(last: string) {
      const { rig, thread, answer } = lateThreads();
      focus = on("task-1");
      const { publish } = await shown(shownAt(1, 9), rig);
      await answer();
      thread.said = 61;
      thread.last = last;
      publish(shownAt(1, 10));
      await flush();
      await answer();
    }
    const news = () => document.querySelector<HTMLButtonElement>(".tasks__news button");

    it("announces a comment that lands below, and a press by key goes to it, the focus to the comment field", async () => {
      await saidBelow("lead");
      const button = present(news(), "the new comment's button");
      expect(button.textContent).toBe("1 new comment");
      button.focus();
      act(() => button.click());
      jumped();
      await flush();
      expect(news()).toBeNull();
      expect(card().textContent).toContain("note 61");
      expect(document.activeElement?.getAttribute("aria-label")).toBe("Comment");
    });

    it("does not announce the person's own comment to them", async () => {
      await saidBelow("user");
      expect(news()).toBeNull();
    });

    it("takes the word away once the person is at the foot", async () => {
      await saidBelow("lead");
      expect(news()).not.toBeNull();
      scrollToFoot();
      expect(news()).toBeNull();
    });

    it("goes to the comment a hand-in names on every press, from the head in review and from the properties after", async () => {
      const { rig, thread, answer } = lateThreads();
      thread.handIn = { by: { kind: "role", address: "impl-1" }, at: 1_040, round: 2, comment: 40, then: null };
      focus = on("task-1");
      const { publish } = await shown(shownAt(1, 9), rig);
      expect(document.querySelector(".tasks__hand-in")).toBeNull();
      await answer();
      const line = (place: string) => document.querySelector(`${place} .tasks__hand-in`);
      const door = () => present(document.querySelector<HTMLButtonElement>(".tasks__hand-in-comment"), "the comment it names");
      expect(line(".tasks__detail-head")?.textContent).toMatch(/^Handed in by impl-1, 2nd time, comment 40 · /);
      expect(line(".tasks__props")).toBeNull();
      for (let press = 0; press < 2; press += 1) {
        scrollCard(0);
        expect(card().textContent).not.toContain("note 40");
        act(() => door().click());
        jumped();
        await flush();
        expect(card().textContent).toContain("comment 40");
        expect(card().textContent).toContain("note 40");
      }

      thread.handIn = { ...thread.handIn, then: { by: { kind: "role", address: "lead" }, at: 41_040, kind: "sendBack" } };
      publish(shownAt(1, 10));
      await flush();
      await answer();
      scrollCard(0);
      expect(line(".tasks__detail-head")).toBeNull();
      expect(line(".tasks__props")?.textContent).toMatch(/^by impl-1, 2nd time, comment 40 · .* · sent back by lead 40s later$/);
    });

    it("says why the board refused to read the task, and not that it is loading", async () => {
      const rig = boardRig({ task: () => Promise.reject({ kind: "board", refusal: { kind: "off" } }) });
      focus = on("task-1");
      await shown(shownAt(1, 9), rig);
      const panel = present(document.querySelector('aside[aria-label="Task task-1"]'), "the open card");
      expect(panel.querySelector('[role="alert"]')?.textContent).toBeTruthy();
      expect(panel.textContent).not.toContain("Loading…");
      expect(panel.querySelector(".tasks__body")).toBeNull();
    });
  });

  it("the history rests compact and opens whole from its heading, its chevron turning", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 9));
    const heading = () => present(document.querySelector<HTMLButtonElement>(".tasks__section--toggle"), "the history's heading");
    expect(heading().getAttribute("aria-expanded")).toBe("false");
    // The toggle is a heading's: a reader reaches the activity by it.
    expect(heading().parentElement?.tagName).toBe("H4");
    expect(heading().querySelector(".kd-chevron")?.className).toBe("kd-chevron");
    act(() => heading().click());
    await flush();
    expect(heading().getAttribute("aria-expanded")).toBe("true");
    expect(heading().querySelector(".kd-chevron")?.className).toBe("kd-chevron kd-chevron--open");
  });

  it("the open task floats over the whole dialog, its toolbar included — not under it in the stage", async () => {
    focus = on("task-1");
    await shown(shownAt(1, 5));
    const card = present(document.querySelector(".tasks__detail"), "the card");
    expect(card.parentElement?.getAttribute("role")).toBe("dialog");
    expect(card.closest(".tasks__stage")).toBeNull();
    // Beside it the team stays in reach; + Task and the close lie under it.
    const team = () => present(document.querySelector(".tasks__head-lead .dropdown__button"), "the team");
    const newTask = () => present(Array.from(document.querySelectorAll("button")).find((one) => one.textContent === DIALOG_WORDS.newTask), "+ Task");
    expect(team().closest("[inert]")).toBeNull();
    expect(newTask().closest("[inert]")).not.toBeNull();
    // Expand is named for what it is; its state is said, not its next press.
    const expand = present(card.querySelector<HTMLButtonElement>('button[aria-label="Expand"]'), "Expand");
    expect(expand.getAttribute("aria-expanded")).toBe("false");
    act(() => expand.click());
    await flush();
    expect(present(card.querySelector('button[aria-label="Expand"]'), "Expand").getAttribute("aria-expanded")).toBe("true");
    // The wide card lies over all of it.
    expect(team().closest("[inert]")).not.toBeNull();
  });

  it("names the project whole in its tip, and leads back to the one a notification took the person from", async () => {
    backTo = "Site";
    await shown(shownAt(1, 5));
    expect(document.querySelector(".tasks__place")?.getAttribute("title")).toBe(teamedProjects()[0]?.name);
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__back"), "Back").click());
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("leaves the list where it is when a work's heading is pressed, and has the keyboard on it again once the card is put away", async () => {
    // Forty more tasks of the epic's, whose own row is out of view.
    const message = shownWith(3, 5, (tasks) => {
      const under = present(tasks.find((task) => task.head.id === "task-1"), "the epic's task");
      return [...tasks, ...Array.from({ length: 40 }, (_, n) => ({ ...under, head: { ...under.head, id: `task-${100 + n}`, uid: `uid-${100 + n}`, title: `Part ${n}` } }))];
    });
    await shown(message);
    const list = () => present(document.querySelector<HTMLElement>(".tasks__list"), "the list");
    const rowOf = (id: string) => document.querySelector(`.tasks__list-item [data-item-focus="${id}"]`);
    const work = () => present(document.querySelector<HTMLElement>(".tasks__list-item button.tasks__work"), "the work's heading");
    const key = async (code: string) => {
      act(() => void present(document.activeElement, "the focus").dispatchEvent(new KeyboardEvent("keydown", { key: code, code, bubbles: true, cancelable: true })));
      await flush();
    };
    const start = 20;
    act(() => {
      list().scrollTop = start;
      list().dispatchEvent(new Event("scroll"));
    });
    act(() => work().focus());
    act(() => work().click());
    await flush();
    expect([focus, list().scrollTop, rowOf("task-6")]).toEqual([on("task-6"), start, null]);
    await key("Escape");
    expect([focus, list().scrollTop]).toEqual([null, start]);
    expect(document.activeElement).toBe(work());

    // The pinned one is a picture of it: the list has the keyboard.
    act(() => {
      list().scrollTop = 200;
      list().dispatchEvent(new Event("scroll"));
    });
    const picture = present(document.querySelector<HTMLElement>(".tasks__work-pinned button"), "the pinned heading");
    act(() => {
      picture.focus();
      picture.click();
    });
    await flush();
    expect(focus).toEqual(on("task-6"));
    await key("Escape");
    expect([focus, list().scrollTop, document.activeElement === list()]).toEqual([null, 200, true]);
    act(() => {
      list().scrollTop = start;
      list().dispatchEvent(new Event("scroll"));
    });

    // The walk goes on from there, and from a group's heading as well.
    const under = (heading: HTMLElement) => {
      const all = [...document.querySelectorAll<HTMLElement>(".tasks__list-item [data-item-focus]")];
      return present(all.slice(all.indexOf(heading)).find((el) => el.matches(".tasks__row-open")), "the row under it").dataset.itemFocus;
    };
    const group = () => present(document.querySelector<HTMLElement>(".tasks__list-item .tasks__group"), "a group's heading");
    for (const heading of [work, group]) {
      act(() => heading().focus());
      const next = present(under(heading()), "its key");
      await key("ArrowDown");
      expect(focus).toEqual(on(next));
      await key("Escape");
    }
  });

  describe("by parent", () => {
    /** Task-6 over task-1 over 101 over 102 over 103, five levels; task-1 over
     * 104 as well, closed. */
    const deep = shownWith(3, 5, (tasks) => {
      const under = present(tasks.find((task) => task.head.id === "task-1"), "the epic's task");
      const made = (n: number, over: string, status: TaskView["head"]["status"] = "todo") => ({ head: { ...under.head, id: `task-${n}`, uid: `uid-${n}`, title: `Part ${n}`, status }, facts: { ...under.facts, epic: over } });
      return [...tasks, made(101, "task-1"), made(102, "task-101"), made(103, "task-102"), made(104, "task-1", "done")];
    });
    const drawn = () => Array.from(document.querySelectorAll<HTMLElement>(".tasks__list-item [data-item-focus]")).map((el) => el.dataset.itemFocus);
    const lead = (label: string) => present(document.querySelector<HTMLButtonElement>(`.tasks__row-lead[aria-label="${label}"]`), label);
    const click = async (el: HTMLElement) => {
      act(() => el.click());
      await flush();
      await flush();
    };
    const key = async (code: string) => {
      act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { code, key: code })));
      await flush();
      await flush();
    };
    const focused = () => (document.activeElement instanceof HTMLElement ? document.activeElement.dataset.itemFocus : undefined);
    const top = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__top button"));
    beforeEach(() => {
      deckView.tasksBy = "parent";
    });

    it("is chosen by the switch, in the project's view, and has the team's folds and filter by status as they were", async () => {
      deckView.tasksBy = "status";
      await shown(deep);
      await click(groupHeading("To do"));
      const kept = deckView.foldedGroups;
      await press("By parent");
      expect([deckView.tasksBy, deckView.foldedGroups]).toEqual(["parent", kept]);
      expect(document.querySelector(".tasks__group, .tasks__list-pinned")).toBeNull();
      expect(drawn()).toContain("task-101");
      await click(present(document.querySelector<HTMLElement>(".tasks__row-label"), "a label"));
      const chips = () => Array.from(document.querySelectorAll(".tasks__filter")).map((chip) => chip.textContent);
      expect(chips()).toHaveLength(1);
      const was = chips();
      await press("By status");
      expect(chips()).toEqual(was);
      await press(present(was[0], "the chip"));
      expect(groupHeading("To do").getAttribute("aria-expanded")).toBe("false");
    });

    it("keeps a parent folded across closing; a line of closed tasks opens for as long as the window is", async () => {
      const { rig } = await shown(deep);
      const closed = drawn().find((one) => one?.startsWith("closed:")) ?? "";
      await click(present(document.querySelector<HTMLElement>(`[data-item-focus="${closed}"]`), "the closed line"));
      expect(drawn()).toContain("task-104");
      await click(lead("Subtasks of task-1"));
      expect(lead("Subtasks of task-1").getAttribute("aria-expanded")).toBe("false");
      expect(deckView.foldedEpics).toEqual([viewAt(3, 5, "task-1").head.uid]);
      act(() => root.unmount());
      root = createRoot(host);
      mount(rig)();
      await flush();
      expect(lead("Subtasks of task-1").getAttribute("aria-expanded")).toBe("false");
      await click(lead("Subtasks of task-1"));
      expect(drawn()).not.toContain("task-104");
      expect(deckView.foldedEpics).toEqual([]);
    });

    it("steps deeper by the arrow and up by the line over it, the keyboard on the row of the task moved from", async () => {
      await shown(deep);
      expect(top()).toEqual([]);
      await click(lead("Show only task-101 and what is under it"));
      expect(drawn()).toEqual(["task-101", "task-102", "task-103"]);
      expect(focused()).toBe("task-101");
      expect(top().map((one) => one.textContent)).toEqual([viewAt(3, 5, "task-1").head.title, "All tasks"]);
      await click(top()[0]);
      expect([drawn()[0], focused()]).toEqual(["task-1", "task-101"]);
      await click(top()[0]);
      expect([drawn()[0], focused(), top().map((one) => one.textContent)]).toEqual(["task-6", "task-1", ["All tasks"]]);
    });

    it("goes from a deep top to all the tasks with the keyboard on the nearest parent drawn, and stays there after closing", async () => {
      const { rig } = await shown(deep);
      await click(lead("Show only task-101 and what is under it"));
      const reopen = async () => {
        act(() => root.unmount());
        root = createRoot(host);
        mount(rig)();
        await flush();
        await flush();
      };
      await reopen();
      expect(drawn()[0]).toBe("task-101");
      // With the task it is under folded, that one stands for it.
      deckView.foldedEpics = [viewAt(3, 5, "task-1").head.uid];
      await reopen();
      await click(top()[1]);
      expect([focused(), top()]).toEqual(["task-1", []]);
      await reopen();
      expect([drawn()[0], top()]).toEqual(["task-6", []]);
    });

    it("shows all that a filter finds, whatever the top, and is back at the top once it goes", async () => {
      await shown(deep);
      await click(lead("Show only task-101 and what is under it"));
      await click(present(document.querySelector<HTMLElement>(".tasks__row-label"), "a label"));
      expect([top(), drawn()[0], document.querySelector('.tasks__row-lead[aria-label^="Show only"]')]).toEqual([[], "task-6", null]);
      await press(present(document.querySelector(".tasks__filter")?.textContent, "the chip"));
      expect([drawn()[0], top().length]).toEqual(["task-101", 2]);
    });

    it("comes back to a task seen from another top without moving this one: its row is there, the open one", async () => {
      await shown(deep);
      await click(lead("Show only task-101 and what is under it"));
      await click(rowOpen("Part 103"));
      await click(top()[1]);
      await click(rowOpen("Ship the docs"));
      expect(drawn()).not.toContain("task-103");
      await walk("Back");
      expect([focus, top()]).toEqual([on("task-103"), []]);
      expect(drawn().slice(0, 4)).toEqual(["task-6", "task-1", "task-101", "task-103"]);
      expect(document.querySelector('.tasks__row-open[aria-pressed="true"]')?.getAttribute("data-item-focus")).toBe("task-103");
    });

    it("keeps the open task's row under its folded parent, and the walk goes on from it", async () => {
      await shown(deep);
      await click(rowOpen("Part 101"));
      await click(lead("Subtasks of task-1"));
      const row = present(document.querySelector<HTMLElement>('[data-item-focus="task-101"]'), "the open row");
      expect(row.querySelector(".tasks__row-now")?.textContent).toBe("open now");
      await key("KeyK");
      expect(focus).toEqual(on("task-1"));
    });

    it("lets no row be dragged", async () => {
      await shown(deep);
      act(() => void pointerAt("pointerdown", rowOpen("Part 101"), 10, 10));
      act(() => void pointerAt("pointermove", window, 80, 80));
      await flush();
      expect(document.querySelector(".tasks__ghost")).toBeNull();
      act(() => void pointerAt("pointerup", window, 80, 80));
    });
  });

  it("heads a parent's tasks by it, a press of which opens it and never closes it, and moves one dragged to a group there", async () => {
    // Epics folded by an earlier build hide nothing, and are kept.
    const kept = [viewAt(3, 5, "task-6").head.uid];
    deckView.foldedEpics = kept;
    const rig = boardRig();
    const { publish } = await shown(shownAt(3, 5), rig);
    const task = () => present(rowOpens().find((row) => row.dataset.itemFocus === "task-1"), "task-1's row");
    const groupOf = (el: HTMLElement) => el.closest<HTMLElement>("[data-drop-group]")?.dataset.dropGroup;
    const work = () => present(document.querySelector<HTMLElement>(".tasks__list-item .tasks__work"), "the work's heading");
    expect(work().querySelector(".tasks__work-title")?.textContent).toBe("Ship the docs");
    for (const press of [1, 2]) {
      act(() => work().click());
      await flush();
      expect(document.querySelector(".tasks__detail")?.getAttribute("aria-label"), `press ${press}`).toBe("Task task-6");
    }
    act(() => void pointerAt("pointerdown", task(), 10, 10));
    await flush();
    act(() => void pointerAt("pointermove", window, 40, 40));
    await flush();
    // The ghost is the row: its columns stand where the row's did.
    const partsOf = (row: Element | null) => [...(row?.children ?? [])].map((part) => part.className);
    expect(partsOf(document.querySelector(".tasks__row--ghost"))).toEqual(partsOf(task().closest(".tasks__row")));
    act(() => void pointerAt("pointerover", groupHeading("In progress"), 40, 300));
    act(() => void pointerAt("pointerup", groupHeading("In progress"), 40, 300));
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "status", to: "in-progress" }] }]);
    publish(heardDelta(3, 5));
    await flush();
    // It stands where it was dropped, under its parent's heading there; the
    // parent was put in progress with it.
    expect([groupOf(task()), groupOf(work()), groupOf(rowOpen("Ship the docs"))]).toEqual(["in-progress", "in-progress", "in-progress"]);
    expect(deckView.foldedEpics).toEqual(kept);
  });

  it("a release after a drag opens nothing; a press that does not travel is a click that opens the row", async () => {
    const rig = boardRig();
    await shown(shownAt(1, 9), rig);
    act(() => void pointerAt("pointerdown", rowOpen("Write the whole brief"), 10, 10));
    await flush();
    act(() => void pointerAt("pointermove", window, 40, 40));
    await flush();
    act(() => void pointerAt("pointerover", groupHeading("In progress"), 40, 300));
    await flush();
    // Release over In progress: the move is asked, the flight ends, the
    // click the release makes opens nothing.
    act(() => {
      pointerAt("pointerup", groupHeading("In progress"), 40, 300);
      rowOpen("Write the whole brief").click();
    });
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "status", to: "in-progress" }] }]);
    expect(document.querySelector(".tasks__ghost")).toBeNull();
    expect(focus).toBeNull();

    // A press that does not travel is a click: the row opens.
    act(() => {
      pointerAt("pointerdown", rowOpen("Review the brief"), 10, 10);
      pointerAt("pointerup", rowOpen("Review the brief"), 10, 10);
      rowOpen("Review the brief").click();
    });
    await flush();
    expect(focus).toEqual(on("task-2"));
  });

  it("a press not yet a drag leaves Escape to the dialog: it peels the dialog's layer, and nothing flies", async () => {
    const onClose = vi.fn();
    await shown(shownAt(1, 9), boardRig(), teamedProjects()[0], false, onClose);
    act(() => void pointerAt("pointerdown", rowOpen("Review the brief"), 10, 10));
    await flush();
    escapeOn();
    await flush();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".tasks__ghost")).toBeNull();
  });

  it("Escape puts a drag back — nothing moves, nothing closes, and the release's click opens nothing", async () => {
    const rig = boardRig();
    const onClose = vi.fn();
    await shown(shownAt(1, 9), rig, teamedProjects()[0], false, onClose);
    act(() => void pointerAt("pointerdown", rowOpens()[0], 10, 10));
    await flush();
    act(() => void pointerAt("pointermove", window, 40, 40));
    await flush();
    expect(document.querySelector(".tasks__ghost")).not.toBeNull();
    act(() => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();
    expect(document.querySelector(".tasks__ghost")).toBeNull();
    act(() => {
      pointerAt("pointerup", rowOpens()[0], 40, 40);
      rowOpens()[0].click();
    });
    await flush();
    expect(focus).toBeNull();
    expect(rig.intents).toEqual([]);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("under StrictMode one release is one move: the drop's IO runs outside any React updater", async () => {
    const rig = boardRig();
    await shown(shownAt(1, 9), rig, teamedProjects()[0], true);
    act(() => {
      pointerAt("pointerdown", rowOpen("Write the whole brief"), 10, 10);
    });
    await flush();
    act(() => {
      pointerAt("pointermove", window, 40, 40);
    });
    await flush();
    act(() => {
      pointerAt("pointerover", groupHeading("Done"), 300, 40);
      pointerAt("pointerup", groupHeading("Done"), 300, 40);
    });
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "status", to: "done" }] }]);
  });

  it("attaches an artifact from the registry, opens it on click, and detaches it", async () => {
    const restorePalette = pinListViewport("palette__list", 400, 640, 34);
    onTestFinished(restorePalette);
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    registry.rows = [{ id: "kd-tasks", title: "KeepDeck Tasks" }];
    const rig = boardRig();
    focus = on("task-1");
    const { publish } = await shown(shownAt(1, 5), rig);
    await flush();
    act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Attach an artifact"]'), "the artifact picker").click());
    await flush();
    act(() => paletteOption("KeepDeck Tasks").click());
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "addArtifact", id: "kd-tasks" }] }]);
    // The board with it attached: the head's artifacts are a field no fact
    // reads, so the rest of the view stays the machine's.
    publish(shownWith(1, 5, (tasks) => tasks.map((task) => ({ ...task, head: { ...task.head, artifacts: ["kd-tasks"] } }))));
    await flush();
    // Attached: the picker has nothing left to offer; the row opens it.
    expect(document.querySelector('button[aria-label="Attach an artifact"]')).toBeNull();
    // The chip opens it; its slug is in its title, the durable half.
    const row = present(buttons().find((b) => b.textContent === "KeepDeck Tasks"), "button \"KeepDeck Tasks\"");
    expect(row.title).toContain("kd-tasks");
    act(() => row.click());
    expect(openArtifact).toHaveBeenCalledWith("ws-1", "kd-tasks");
    act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Detach kd-tasks"]'), "Detach kd-tasks").click());
    await flush();
    expect(lastOf(rig.intents)).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "removeArtifact", id: "kd-tasks" }] });
  });

  it("attaches what the text names, from the line that says so, and the line goes with it", async () => {
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    registry.rows = [{ id: "kd-tasks", title: "KeepDeck Tasks" }];
    const read = present(details.find((one) => one.life === 1 && one.version === 5 && one.task.id === "task-1"), "task-1's details").task;
    const rig = boardRig({ task: async () => ({ life: 1, version: 5, rev: null, answer: { kind: "details", task: { ...read, body: "As kd-tasks has it." } } }) });
    focus = on("task-1");
    const { publish } = await shown(shownAt(1, 5), rig);
    await flush();
    const line = () => document.querySelector('[role="group"][aria-label="Named in the text"]');
    expect(line()?.textContent).toContain("KeepDeck Tasks");
    await act(async () => present(line()?.querySelector<HTMLButtonElement>('button[aria-label="Attach kd-tasks"]'), "its +").click());
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "addArtifact", id: "kd-tasks" }] }]);
    expect(line()).not.toBeNull();
    publish(shownWith(1, 5, (tasks) => tasks.map((task) => ({ ...task, head: { ...task.head, artifacts: ["kd-tasks"] } }))));
    await flush();
    expect(line()).toBeNull();
    expect(document.querySelector(".tasks__tag--artifact")?.textContent).toContain("v1 · ");
  });

  it("attaches several from one window: two before the first answer, each row marked by the board alone", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    registry.rows = [{ id: "kd-a", title: "First" }, { id: "kd-b", title: "Second" }];
    const answers: ((asked: Asked) => void)[] = [];
    const rig = boardRig({ intent: () => new Promise<Asked>((resolve) => void answers.push(resolve)) });
    focus = on("task-1");
    const { publish } = await shown(shownAt(1, 5), rig);
    await flush();
    act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Attach an artifact"]'), "the artifact picker").click());
    await flush();
    const marks = () => ["First", "Second"].map((name) => paletteOption(name).getAttribute("aria-checked"));
    const attach = (id: string) => ({ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "addArtifact", id }] });
    act(() => paletteOption("First").click());
    act(() => paletteOption("First").click());
    act(() => paletteOption("Second").click());
    await flush();
    // Each asked for once, alone; nothing is marked before the board has it.
    expect(rig.intents).toEqual([attach("kd-a"), attach("kd-b")]);
    expect(marks()).toEqual(["false", "false"]);
    await act(async () => answers[1]?.({ kind: "refused", refusal: { kind: "not-on-team" } }));
    // The other lands after it, and does not take its words away.
    await act(async () => answers[0]?.(appliedAs(null)));
    publish(shownWith(1, 5, (tasks) => tasks.map((task) => ({ ...task, head: { ...task.head, artifacts: ["kd-a"] } }))));
    await flush();
    // The one refused is not marked, and the foot says why.
    expect(marks()).toEqual(["true", "false"]);
    expect(document.querySelector(".palette__note")?.textContent).toBe(notAppliedWords({ kind: "refused", refusal: { kind: "not-on-team" } }, PERSON));
    // The field behind the window says it no more: an act was done since.
    expect(panelAlert()).toBeUndefined();
    // Neither has moved, and a press on the marked one takes it off; the
    // words of the press before go with it.
    expect([...document.querySelectorAll(".palette__name")].map((name) => name.textContent)).toEqual(["First", "Second"]);
    act(() => paletteOption("First").click());
    expect(lastOf(rig.intents)).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "removeArtifact", id: "kd-a" }] });
    expect(document.querySelector(".palette__note")?.textContent).toBe("");
  });

  it("strikes an attached artifact out as gone only once the registry says so", async () => {
    const withOne = shownWith(1, 5, (tasks) => tasks.map((task) => ({ ...task, head: { ...task.head, artifacts: ["kd-tasks"] } })));
    const chip = () => present(buttons().find((b) => b.textContent === "kd-tasks"), "the artifact's chip");
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    focus = on("task-1");
    const answers: { rows: typeof registry.rows; className: string; unread: boolean; why: string }[] = [
      { rows: "silent", className: "tasks__link", unread: false, why: "kd-tasks" },
      { rows: "refuses", className: "tasks__link", unread: true, why: "Artifacts cannot be read — kd-tasks" },
      { rows: [], className: "tasks__link tasks__link--gone", unread: false, why: "No longer published — kd-tasks" },
    ];
    openArtifact.mockClear();
    for (const { rows, className, unread, why } of answers) {
      act(() => root.unmount());
      root = createRoot(host);
      registry.rows = rows;
      await shown(withOne);
      await flush();
      expect([chip().className, text().includes("Artifacts cannot be read")]).toEqual([className, unread]);
      // It opens nothing, and the keyboard still comes to it and to its why.
      chip().focus();
      expect([document.activeElement === chip(), chip().getAttribute("aria-disabled"), chip().title]).toEqual([true, "true", why]);
      act(() => chip().click());
      expect(openArtifact).not.toHaveBeenCalled();
    }
  });

  it("makes the open task wait on another from the + of its links, opens a blocker by its row, and lets it go by its ×", async () => {
    const restorePalette = pinListViewport("palette__list", 400, 640, 34);
    onTestFinished(restorePalette);
    const rig = boardRig({
      task: (project, id, read) =>
        read.kind === "links"
          ? Promise.resolve({ life: 3, version: 3, rev: null, answer: { kind: "links", links: { canAddDependant: true, chainStarts: [] } } })
          : read.kind === "candidates"
            ? Promise.resolve({ life: 3, version: 3, rev: null, answer: { kind: "candidates", candidates: { offered: ["task-4"], refused: [] } } })
            : exampleDetails(rig.feed, project, id),
    });
    focus = on("task-5");
    const { publish } = await shown(shownAt(3, 3), rig);
    await flush();
    await linksAs("Blocker");
    expect(document.querySelector(".palette__section")?.textContent).toBe("task-5 waits until it is done");
    act(() => paletteOption("Another's task").click());
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-5", changes: [{ kind: "addBlocker", id: "task-4" }] }]);
    // The board tells of it: its list is open, on it.
    expect(freshRows()).toEqual([]);
    publish(shownWith(3, 3, (tasks) => tasks.map((task) => (task.head.id === "task-5" ? { ...task, head: { ...task.head, blockedBy: ["task-4"] }, facts: { ...task.facts, blockedBy: ["task-4"] } } : task))));
    await flush();
    expect(freshRows()).toEqual(["Another's task"]);

    // A task that waits: its blocker is let go by its cross.
    act(() => root.unmount());
    root = createRoot(host);
    focus = on("task-2");
    const waiting = await shown(shownAt(1, 9));
    act(() => present(document.querySelector<HTMLButtonElement>('button[aria-label="Stop waiting on task-1"]'), "task-1's cross").click());
    await flush();
    expect(waiting.rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [removeBlocker("task-1")] }]);
    expect(focus).toEqual(on("task-2"));
    act(() => present(document.querySelector<HTMLButtonElement>('.tasks__link-row button[data-task="task-1"]'), "task-1's row").click());
    expect(focus).toEqual(on("task-1"));
  });

  it("opens a task that waits with its parent by its lock, the card saying so though it has no blocker of its own; each task it names opens", async () => {
    focus = null;
    await shown(shownWith(1, 9, (tasks) => tasks.map((task) => (task.head.id === "task-2" ? { ...task, facts: { ...task.facts, blockedBy: [], openBlockers: [], waitingParent: { id: "task-1", blockers: [] } } } : task))));
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__row-lock"), "task-2's lock").click());
    await flush();
    const said = present(document.querySelector(".tasks__links-held"), "why it is held");
    expect([focus, said.textContent]).toEqual([on("task-2"), "Waits with task-1, which is Blocked"]);
    // Pressed again, the card open and scrolled on: that line comes into view.
    const seen = vi.spyOn(Element.prototype, "scrollIntoView");
    onTestFinished(() => seen.mockRestore());
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__row-lock"), "task-2's lock").click());
    await flush();
    expect(seen.mock.contexts).toEqual([said.closest("[data-row]")]);
    act(() => present(said.querySelector<HTMLButtonElement>("button"), "its parent").click());
    expect(focus).toEqual(on("task-1"));
  });

  it("opens a row's own task on what it waits on by its sign, and the blocker by the sign's box — never putting the open one away", async () => {
    focus = on("task-2");
    await shown(shownAt(1, 9));
    const waits = () => present([...document.querySelectorAll<HTMLButtonElement>(".tasks__link-tab")].find((tab) => tab.textContent?.startsWith("Waits on")), "the links' tab");
    const sign = () => present(document.querySelector<HTMLButtonElement>(".tasks__row .tasks__tag--blocking"), "task-2's sign");
    act(() => waits().click());
    expect(waits().getAttribute("aria-expanded")).toBe("false");
    act(() => sign().click());
    expect([focus, waits().getAttribute("aria-expanded")]).toEqual([on("task-2"), "true"]);

    // The box over it: Escape is its own, and the card's only after it.
    const box = () => document.querySelector(".tasks__box");
    const rests = () => {
      vi.useFakeTimers();
      act(() => void present(sign().closest(".kd-tip__anchor"), "the sign's place").dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
      act(() => void vi.advanceTimersByTime(500));
      vi.useRealTimers();
    };
    rests();
    expect(box()).not.toBeNull();
    act(() => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })));
    expect([box(), focus]).toEqual([null, on("task-2")]);
    act(() => void present(sign().closest(".kd-tip__anchor"), "the sign's place").dispatchEvent(new MouseEvent("mouseout", { bubbles: true })));
    rests();
    act(() => present(box()?.querySelector("button"), "the blocker").click());
    expect([box(), focus]).toEqual([null, on("task-1")]);
    rests();
    act(() => present(box()?.querySelector("button"), "the blocker").click());
    expect(focus).toEqual(on("task-1"));
  });

  it("opens a row's own task on what its sign says, with no card open and over another task's", async () => {
    // task-2 waits on task-1.
    await shown(shownAt(1, 9));
    const sign = () => present(document.querySelector<HTMLButtonElement>(".tasks__row .tasks__tag--blocking"), "task-2's sign");
    const waits = () => [...document.querySelectorAll(".tasks__link-row .tasks__link-open")].map((link) => link.getAttribute("data-task"));
    const pressed = async () => {
      act(() => sign().click());
      await flush();
      expect([focus, waits()]).toEqual([on("task-2"), ["task-1"]]);
    };
    expect([focus, document.querySelector(".tasks__detail")]).toEqual([null, null]);
    await pressed();
    act(() => present(document.querySelector<HTMLButtonElement>('.tasks__row-open[data-item-focus="task-1"]'), "task-1's row").click());
    expect(focus).toEqual(on("task-1"));
    await pressed();
  });

  it("a card just opened by a sign stands at its top, its links in view there under its fields", async () => {
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: async (project, id, asked) => {
        const answered = await exampleDetails(rig.feed, project, id);
        if (asked.kind !== "details" || answered.answer.kind !== "details") return answered;
        const comments = Array.from({ length: 40 }, (_, at) => ({ n: at + 1, at: 1_000 + at, from: "lead", body: `Word ${at + 1}` }));
        return { ...answered, answer: { kind: "details", task: { ...answered.answer.task, comments } } };
      },
    });
    // Lower than what is in it: there is somewhere to scroll.
    onTestFinished(pinListViewport("tasks__detail-body", 300, 440, 40));
    await shown(shownAt(1, 9), rig);
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__row .tasks__tag--blocking"), "task-2's sign").click());
    await flush();
    await act(() => new Promise((done) => setTimeout(done, 60)));
    const body = present(document.querySelector<HTMLElement>(".tasks__detail-body"), "the card");
    expect([focus, body.scrollTop]).toEqual([on("task-2"), 0]);
  });

  it("shows a linked task at a glance where the pointer rests on its link — read once, with nothing in it to press — and a press of the link opens it", async () => {
    focus = on("task-2");
    const read: string[] = [];
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: async (project, id, asked) => {
        if (asked.kind !== "details") return new Promise(() => {});
        read.push(id);
        const answered = await exampleDetails(rig.feed, project, id);
        if (answered.answer.kind !== "details") return answered;
        return { ...answered, answer: { kind: "details", task: { ...answered.answer.task, body: "It leans on task-2.", comments: [{ n: 1, at: 1_000, from: "lead", body: "The last word." }] } } };
      },
    });
    await shown(shownAt(1, 9), rig);
    await flush();
    const link = () => present(document.querySelector<HTMLButtonElement>('.tasks__link-row [data-task="task-1"]'), "the blocker's link");
    // One tip over a link, and it is this one.
    expect(document.querySelectorAll("[data-task][title], [data-task] [title]")).toHaveLength(0);
    read.length = 0;
    vi.useFakeTimers();
    act(() => void present(link().closest(".kd-tip__anchor"), "the link's place").dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => void vi.advanceTimersByTime(500));
    vi.useRealTimers();
    const glance = () => document.querySelector(".tasks__glance");
    expect(glance()?.textContent).toContain("Write the whole brief");
    await flush();
    expect(read).toEqual(["task-1"]);
    expect(glance()?.textContent).toContain("It leans on task-2.");
    expect(glance()?.textContent).toContain("The last word.");
    expect(glance()?.querySelector("button")).toBeNull();
    act(() => void link().dispatchEvent(new MouseEvent("pointerdown", { bubbles: true })));
    act(() => link().click());
    expect([glance(), focus]).toEqual([null, on("task-1")]);
  });

  it("shows a work's parent at a glance where the pointer rests on its heading, with no card open — read once, no other tip there — and a press opens it", async () => {
    const read: string[] = [];
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: async (project, id, asked) => {
        if (asked.kind !== "details") return new Promise(() => {});
        read.push(id);
        return exampleDetails(rig.feed, project, id);
      },
    });
    await shown(shownAt(3, 5), rig);
    const work = present(document.querySelector<HTMLElement>(".tasks__list-item .tasks__work"), "the work's heading");
    expect(work.querySelectorAll("[title]")).toHaveLength(0);
    const glance = () => document.querySelector(".tasks__glance");
    vi.useFakeTimers();
    act(() => void present(work.querySelector(".kd-tip__anchor"), "the heading's words").dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
    act(() => void vi.advanceTimersByTime(500));
    vi.useRealTimers();
    expect(glance()?.textContent).toContain("task-6");
    expect(glance()?.textContent).toContain("Ship the docs");
    await flush();
    expect([read, focus]).toEqual([["task-6"], null]);
    const title = present(work.querySelector<HTMLElement>(".tasks__work-title"), "its words");
    act(() => void title.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true })));
    act(() => title.click());
    expect([glance(), focus]).toEqual([null, on("task-6")]);
  });

  it("brings the links of the open card into view for its row's sign, wherever the card was scrolled to", async () => {
    // A card that shows five of its rows at a time.
    restoreCard();
    restoreCard = pinListViewport("tasks__detail-body", 200, 440, 40);
    focus = on("task-2");
    const comments = Array.from({ length: 60 }, (_, i) => ({ n: i + 1, at: 1_000 + i, from: "lead", body: `note ${i + 1}` }));
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: async (project, id, read) => {
        const answered = await exampleDetails(rig.feed, project, id);
        if (read.kind !== "details" || answered.answer.kind !== "details") return new Promise(() => {});
        return { ...answered, answer: { kind: "details", task: { ...answered.answer.task, comments } } };
      },
    });
    await shown(shownAt(1, 9), rig);
    await flush();
    const list = present(document.querySelector<HTMLElement>(".tasks__detail-body"), "the card's rows");
    act(() => {
      list.scrollTop = 1_600;
      list.dispatchEvent(new Event("scroll"));
    });
    expect(document.querySelector(".tasks__links")).toBeNull();
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__row .tasks__tag--blocking"), "task-2's sign").click());
    await flush();
    // The page's own word that it scrolled.
    act(() => void list.dispatchEvent(new Event("scroll")));
    expect(document.querySelector(".tasks__links")).not.toBeNull();
  });

  it("takes a task out of the epic by its ×, and says why not under the links, though they were scrolled away", async () => {
    // A card that shows five of its rows at a time.
    restoreCard();
    restoreCard = pinListViewport("tasks__detail-body", 200, 440, 40);
    const rig = boardRig({ intent: () => Promise.resolve({ kind: "refused", refusal: { kind: "self-blocker" } }) });
    focus = on("task-6");
    const message = shownWith(3, 5, (tasks) => {
      const under = present(tasks.find((task) => task.head.id === "task-1"), "the epic's task");
      return [...tasks, ...Array.from({ length: 30 }, (_, n) => ({ ...under, head: { ...under.head, id: `task-${100 + n}`, uid: `uid-${100 + n}` } }))];
    });
    await shown(message, rig);
    await press("25 more open");
    const list = present(document.querySelector<HTMLElement>(".tasks__detail-body"), "the card's rows");
    act(() => {
      list.scrollTop = 1000;
      list.dispatchEvent(new Event("scroll"));
    });
    await flush();
    expect(document.querySelector(".tasks__links-line")).toBeNull();
    const cross = present(document.querySelector<HTMLButtonElement>('.tasks__link-row .ui-remove[aria-label^="Take task-"]'), "a task's cross");
    const id = present(cross.getAttribute("aria-label")?.match(/task-\d+/)?.[0], "whose it is");
    act(() => cross.click());
    await flush();
    // The page's own word that it scrolled.
    act(() => void list.dispatchEvent(new Event("scroll")));
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id, expectedParent: "task-6", oldParentAssignmentV: 0, changes: [{ kind: "parent", to: null }] }]);
    expect(document.querySelector(".tasks__links-line")?.closest("[data-row]")?.textContent).toContain("A task cannot block itself");
  });

  it("takes a task that waits on it off again by a press on its chosen row", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const rig = boardRig({
      task: (project, id, read) =>
        read.kind === "links"
          ? Promise.resolve({ life: 1, version: 9, rev: null, answer: { kind: "links", links: { canAddDependant: true, chainStarts: [] } } })
          : read.kind === "candidates"
            ? Promise.resolve({ life: 1, version: 9, rev: null, answer: { kind: "candidates", candidates: { offered: [], refused: [] } } })
            : exampleDetails(rig.feed, project, id),
    });
    focus = on("task-1");
    await shown(shownAt(1, 9), rig);
    await flush();
    act(() => menuOf("task-1").click());
    act(() => menuItem("Blocks…").click());
    await flush();
    const row = paletteOption(viewAt(1, 9, "task-2").head.title);
    expect(row.getAttribute("aria-checked")).toBe("true");
    act(() => row.click());
    await flush();
    // The link is the waiting task's: it is the one that changes.
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [removeBlocker("task-1")] }]);
  });

  it("links from the task's menu the other way round — a task that waits on this one — and Escape shuts only the palette", async () => {
    const restorePalette = pinListViewport("palette__list", 400, 640, 34);
    onTestFinished(restorePalette);
    const rig = boardRig({
      task: (project, id, read) =>
        read.kind === "links"
          ? Promise.resolve({ life: 3, version: 3, rev: null, answer: { kind: "links", links: { canAddDependant: true, chainStarts: [] } } })
          : read.kind === "candidates"
            ? Promise.resolve({ life: 3, version: 3, rev: null, answer: { kind: "candidates", candidates: { offered: ["task-4"], refused: [] } } })
            : exampleDetails(rig.feed, project, id),
    });
    focus = on("task-5");
    await shown(shownAt(3, 3), rig);
    await flush();
    // Escape closes the palette, not the open task under it.
    act(() => menuOf("task-5").click());
    act(() => menuItem("Blocks…").click());
    await flush();
    act(() => present(document.querySelector<HTMLInputElement>(".palette__field"), "the palette's field").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(document.querySelector('aside[aria-label="Task task-5"]')).not.toBeNull();
    act(() => menuOf("task-5").click());
    act(() => menuItem("Blocks…").click());
    await flush();
    expect(document.querySelector<HTMLInputElement>(".palette__field")?.placeholder).toBe("Find a task that waits on task-5…");
    act(() => paletteOption("Another's task").click());
    await flush();
    // The link is made on the waiting task: task-4 now waits on task-5.
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-4", changes: [{ kind: "addBlocker", id: "task-5" }] }]);
  });

  it("opens on a task of another team when a link names it — the board switches to that team", async () => {
    focus = on("task-3");
    await shown(shownAt(2, 14));
    expect(document.querySelector('aside[aria-label="Task task-3"]')).not.toBeNull();
    expect(text()).toContain("Ship the site");
    expect(rowTitles()).toEqual(["Ship the site"]);
  });

  it("opens on the team the stage has open, and shows the whole project at the cards level", async () => {
    stageTeam = "team-2";
    await shown(shownAt(2, 14));
    expect(rowTitles()).toEqual(["Ship the site"]);
    act(() => root.unmount());
    root = createRoot(host);
    // Another launch: no team's board was shown in it yet.
    stageTeam = null;
    await shown(shownAt(2, 14));
    expect(teamPicked()).toBe("All teams");
    expect(rowTitles()).toEqual(expect.arrayContaining(["Write the whole brief", "Ship the site"]));
  });

  it("the stage moving under the open dialog does not move the board", async () => {
    stageTeam = "team-2";
    const { render } = await shown(shownAt(2, 14));
    stageTeam = "team-1";
    render();
    await flush();
    expect(rowTitles()).toEqual(["Ship the site"]);
  });

  it("another project under the open dialog opens its board from ITS stage, not the old choice", async () => {
    const rig = boardRig();
    const [project] = teamedProjects();
    // The same teams under another id: without the remount the old choice
    // (web) would still name a team there and keep the board on it.
    const twin = { ...project, id: "ws-3" };
    stageTeam = "team-2";
    const { render, publish } = await shown(shownAt(1, 1), rig, project);
    expect(teamPicked()).toBe("web");
    // A board new to its project holds nothing of it — no task, no team's
    // facts — so the machine publishes ws-3's as it published ws-1's.
    const empty = shownAt(1, 1);
    if (empty.kind !== "board") throw new Error("a Board at 1@1");
    publish({ ...empty, project: twin.id });
    stageTeam = "team-1";
    render(twin);
    await flush();
    expect(teamPicked()).toBe("api");
  });

  it("another team's list is a list of its own: its groups as they were, and nothing of the last one's held", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    // Life 2 at 14: each team has a task.
    await shown(shownAt(2, 14));
    const folded = () => groupHeading("To do").getAttribute("aria-expanded") === "false";
    const list = () => present(document.querySelector(".tasks__list"), "the list");
    const choose = async (team: string) => {
      act(() => present(pickerNamed("Team"), "the team's field").click());
      await flush();
      act(() => paletteOption(team).click());
      await flush();
    };
    const apis = list();
    act(() => groupHeading("To do").click());
    await flush();
    // The person's own fold is played in the list that stands.
    expect([folded(), list() === apis]).toEqual([true, true]);
    await choose("web");
    expect([folded(), list() === apis]).toEqual([false, false]);
    await choose("api");
    expect(folded()).toBe(true);
  });

  it("the choice of a team opens on what is chosen, though all of them stand first: Enter there changes nothing", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    await shown(shownAt(2, 14));
    const enter = async () => {
      act(() => present(pickerNamed("Team"), "the team's field").click());
      await flush();
      const options = [...document.querySelectorAll(".palette__item")];
      const on = document.querySelector(".palette__item--active")?.textContent;
      act(() => void document.querySelector(".palette__field")?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
      await flush();
      return [options[0]?.textContent?.startsWith("All teams"), on, teamPicked()];
    };
    expect(await enter()).toEqual([true, expect.stringMatching(/^api/), "api"]);
    act(() => present(pickerNamed("Team"), "the team's field").click());
    await flush();
    act(() => paletteOption("All teams").click());
    await flush();
    expect(await enter()).toEqual([true, expect.stringMatching(/^All teams/), "All teams"]);
  });

  it("the team is chosen in the palette, and Tasks opened again with none on the stage is on the team shown last", async () => {
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const rig = boardRig();
    await shown(shownAt(1, 9), rig);
    expect(teamPicked()).toBe("api");
    act(() => present(pickerNamed("Team"), "the team's field").click());
    await flush();
    expect(paletteOption("api").getAttribute("aria-checked")).toBe("true");
    act(() => paletteOption("web").click());
    await flush();
    expect(document.querySelector(".palette")).toBeNull();
    expect(teamPicked()).toBe("web");

    /** Tasks closed and opened again over the same boards. */
    const reopened = async (stage: string | null) => {
      act(() => root.unmount());
      root = createRoot(host);
      stageTeam = stage;
      mount(rig)();
      await flush();
      return teamPicked();
    };
    expect(await reopened(null)).toBe("web");
    expect(await reopened("team-1")).toBe("api");
  });

  it("a board opened by a team's line starts on that team, and another project under it on ITS stage's", async () => {
    const rig = boardRig();
    const [project] = teamedProjects();
    // The same teams under another id: a target without its project
    // would keep the new board on web.
    const twin = { ...project, id: "ws-3" };
    stageTeam = "team-1";
    target = { projectId: "ws-1", teamId: "team-2" };
    const { render, publish } = await shown(shownAt(1, 1), rig, project);
    expect(teamPicked()).toBe("web");
    const empty = shownAt(1, 1);
    if (empty.kind !== "board") throw new Error("a Board at 1@1");
    publish({ ...empty, project: twin.id });
    render(twin);
    await flush();
    expect(teamPicked()).toBe("api");
  });

  describe("a project switched under an open card", () => {
    /** The first project's board shown as at 2@`version`, and a second
     * project whose board holds tasks of its own under the same ids. */
    async function twoBoards(rig = boardRig(), version = 15) {
      const [project] = teamedProjects();
      const other = { ...project, id: "ws-3" };
      const { render, publish } = await shown(shownAt(2, version), rig, project);
      const theirs = shownWith(2, version, (tasks) =>
        tasks.map((task) => ({ ...task, head: { ...task.head, uid: `other-${task.head.uid}`, title: `Other: ${task.head.title}` } })),
      );
      if (theirs.kind !== "board") throw new Error(`a Board at 2@${version}`);
      publish({ ...theirs, project: other.id });
      const show = async (next: Project) => {
        render(next);
        await flush();
      };
      return { project, other, show };
    }
    const card = () => document.querySelector("aside.tasks__detail");
    const cardTitle = () => card()?.querySelector(".tasks__detail-title")?.textContent;

    it("closes the card instead of opening the other project's task of the same number, and opens it again on the way back", async () => {
      focus = on("task-1");
      const { project, other, show } = await twoBoards();
      expect(cardTitle()).toBe("Write the whole brief");
      await show(other);
      expect(rowTitles()).toContain("Other: Write the whole brief");
      expect(card()).toBeNull();
      await show(project);
      expect(cardTitle()).toBe("Write the whole brief");
    });

    it("opens the other board on the stage's team, not on the team of its task of the same number", async () => {
      // At 2@14 task-3 is web's, the second team; the stage has api open.
      focus = on("task-3");
      stageTeam = "team-1";
      const { other, show } = await twoBoards(boardRig(), 14);
      expect(teamPicked()).toBe("web");
      await show(other);
      expect(teamPicked()).toBe("api");
    });

    it("a click on the task of the same number there opens it, for that project", async () => {
      focus = on("task-1");
      const { other, show } = await twoBoards();
      await show(other);
      act(() => rowOpen("Other: Write the whole brief").click());
      await flush();
      expect(focus).toEqual({ projectId: "ws-3", taskId: "task-1" });
      expect(cardTitle()).toBe("Other: Write the whole brief");
    });

    it("a copy answered after the switch is the old board's: nothing opens on the new one", async () => {
      const copy = heldIntent(appliedAs("task-1", viewAt(2, 15, "task-1")));
      focus = on("task-1");
      const { other, show } = await twoBoards(boardRig({ intent: copy.intent }));
      act(() => menuOf("task-1").click());
      act(() => menuItem("Duplicate").click());
      await flush();
      const dialog = present(document.querySelector('.confirm[role="dialog"]'), "the confirm");
      act(() => present(Array.from(dialog.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent === "Duplicate"), "button \"Duplicate\"").click());
      focus = null;
      await show(other);
      copy.release();
      await flush();
      expect(focus).toEqual(on("task-1"));
      expect(card()).toBeNull();
    });
  });

  it("a board a link opened on another team stays there when the task is put away", async () => {
    focus = on("task-3");
    await shown(shownAt(2, 14));
    act(() => button("Close").click());
    await flush();
    expect(focus).toBeNull();
    expect(rowTitles()).toEqual(["Ship the site"]);
  });

  it("a second link while the dialog is up moves the board to ITS task's team, pinned choice or not", async () => {
    focus = on("task-3");
    const { render } = await shown(shownAt(2, 14));
    // Putting the task away pins web as the choice…
    act(() => button("Close").click());
    await flush();
    expect(teamPicked()).toBe("web");
    // …and a link to api's task still outranks it: the modal router only
    // refocuses an open dialog, it does not remount it.
    focus = on("task-1");
    render();
    await flush();
    expect(teamPicked()).toBe("api");
    expect(document.querySelector('aside[aria-label="Task task-1"]')).not.toBeNull();
  });

  it("+ Task on a board a link opened creates into THAT team, not the first", async () => {
    const rig = boardRig();
    focus = on("task-3");
    await shown(shownAt(2, 13), rig);
    act(() => button("+ Task").click());
    await flush();
    typeInto(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field"), "Also web's");
    await flush();
    act(() => button("Create task").click());
    await flush();
    expect(rig.intents).toEqual([{ kind: "create", task: expect.objectContaining({ title: "Also web's", teamId: "team-2" }), uid: expect.any(String) }]);
  });

  it("keeps a refused comment in the composer, and a draft does not follow the person to another task", async () => {
    let refuse = true;
    const long = "x".repeat(4001);
    const cap = publishedFacts().caps.comment;
    const rig = boardRig({
      intent: () => Promise.resolve(refuse ? { kind: "refused", refusal: { kind: "not-on-team" } } : appliedAs(null)),
      // The board's measure of the long draft: past its cap, and why.
      measure: (field, text) =>
        Promise.resolve({ kept: text.length, cap, problem: text === long ? { kind: "field-cap", field, length: text.length, max: cap } : null }),
    });
    const { publish } = await shown(shownAt(2, 1), rig);
    act(() => rowOpen("Write the whole brief").click());
    await flush();
    const composer = () => present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field");
    // Over the cap, as the board measured it: Comment is off, the count is
    // marked, and the draft stays.
    typeInto(composer(), long);
    await flush();
    expect(button("Comment").disabled).toBe(true);
    expect(composer().value).toHaveLength(4001);
    expect(document.querySelector(".tasks__detail-composer .tasks__count--over")?.textContent).toBe(`4001/${cap}`);

    // A refusal the composer could not foresee comes back from the board:
    // the draft stays, the refusal shows.
    typeInto(composer(), "a note the board refuses");
    await flush();
    act(() => button("Comment").click());
    await flush();
    await flush();
    expect(text()).toContain("outside your team");
    expect(composer().value).toBe("a note the board refuses");

    refuse = false;
    typeInto(composer(), "a note for task-1");
    act(() => rowOpen("Review the brief").click());
    await flush();
    expect(composer().value).toBe("");
    typeInto(composer(), "for task-2");
    await flush();
    act(() => button("Comment").click());
    await flush();
    await flush();
    expect(lastOf(rig.intents)).toEqual({ kind: "change", expectedAssignmentV: 0, id: "task-2", changes: [{ kind: "comment", body: "for task-2" }] });
    expect(rig.intents.filter((op) => op.kind === "change" && op.id === "task-1")).toHaveLength(1);
    publish(heardDelta(2, 1));
    await flush();
    expect(composer().value).toBe("");
  });

  it("keeps a comment being written while a task its brief names is looked at", async () => {
    await shownSaying("After task-2.", "Which one?");
    const field = () => present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field");
    typeInto(field(), "The second, as ");
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__body .tasks__ref"), "the key in the brief").click());
    await flush();
    expect(focus).toEqual(on("task-2"));
    expect(field().value).toBe("");
    act(() => rowOpen("Write the whole brief").click());
    await flush();
    expect(field().value).toBe("The second, as ");
  });

  /** One of the open card's two arrows. */
  const arrow = (way: "Back" | "Forward") => present(document.querySelector<HTMLButtonElement>(`.tasks__trail button[aria-label^="${way}"]`), `the arrow ${way}`);
  /** It pressed, and the card come to read. */
  const walk = async (way: "Back" | "Forward") => {
    act(() => arrow(way).click());
    await flush();
    await flush();
  };
  const leads = (way: "Back" | "Forward") => (arrow(way).disabled ? null : arrow(way).getAttribute("aria-label"));

  it("opens a task that names the open one at the comment that does, its thread read late, once; and Back stands on the row pressed before the mentions are read again", async () => {
    restoreCard();
    restoreCard = pinListViewport("tasks__detail-body", 200, 440, 40);
    const comments = Array.from({ length: 60 }, (_, i) => ({ n: i + 1, at: 1_000 + i, from: "lead", body: `note ${i + 1}` }));
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => (release = resolve));
    let asked = 0;
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: async (project, id, read) => {
        const answered = await exampleDetails(rig.feed, project, id);
        if (read.kind === "mentions") {
          // The first two times: as the card opens, and as the list does.
          if (id !== "task-1" || ++asked > 2) return new Promise(() => {});
          return { ...answered, answer: { kind: "mentions", mentions: [{ uid: uidOf("task-2"), at: 1, title: false, places: [{ kind: "comment", n: 40 }, { kind: "brief" }] }] } };
        }
        if (read.kind !== "details" || answered.answer.kind !== "details") return new Promise(() => {});
        if (id === "task-2") await gate;
        return { ...answered, answer: { kind: "details", task: { ...answered.answer.task, comments } } };
      },
    });
    focus = on("task-1");
    const { render } = await shown(shownAt(1, 9), rig);
    await flush();
    await press("Mentions 1");
    const row = () => document.querySelector<HTMLButtonElement>('.tasks__link-row button[data-task="task-2"]');
    expect(present(row(), "the task that names it").textContent).toContain("comment 40 and 1 more place");
    const card = () => present(document.querySelector<HTMLElement>(".tasks__detail-body"), "the card's rows");
    // The page's own word that it scrolled.
    const scrolled = () => act(() => void card().dispatchEvent(new Event("scroll")));
    act(() => present(row(), "it").click());
    await flush();
    expect([focus, card().scrollTop]).toEqual([on("task-2"), 0]);
    release();
    await flush();
    await flush();
    scrolled();
    const said = () => [...document.querySelectorAll(".tasks__comment-body")].map((one) => one.textContent);
    expect(said()).toContain("note 40");
    // Drawn anew, it starts at its top as any other.
    act(() => button("+ Task").click());
    await flush();
    act(() => button("+ Task").click());
    await flush();
    render();
    await flush();
    scrolled();
    expect([focus, card().scrollTop]).toEqual([on("task-2"), 0]);

    await walk("Back");
    expect([focus, asked]).toEqual([on("task-1"), 3]);
    expect(document.activeElement).toBe(present(row(), "the row pressed"));
  });

  it("says why the mentions were not read in their list, and asks again as it is opened", async () => {
    const answers: (() => Promise<Answered<PageAnswer>>)[] = [];
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: (project, id, read) => {
        if (read.kind !== "mentions") return exampleDetails(rig.feed, project, id);
        return answers.shift()?.() ?? new Promise(() => {});
      },
    });
    answers.push(() => Promise.reject(new Error("the bridge is down")));
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => (release = resolve));
    answers.push(() => gate.then(async () => ({ ...(await exampleDetails(rig.feed, "ws-1", "task-1")), answer: { kind: "mentions", mentions: [{ uid: uidOf("task-2"), at: 1, title: true, places: [] }] } })));
    focus = on("task-1");
    await shown(shownAt(1, 9), rig);
    await press("Mentions ?");
    expect(document.querySelector(".tasks__link-failed")?.textContent).toBe("The mentions were not read");
    release();
    await flush();
    await flush();
    expect([document.querySelector(".tasks__link-failed"), document.querySelector(".tasks__link-where")?.textContent]).toEqual([null, "in the title"]);
  });

  it("starts a card opened again with no mentions when they were not read before, not with that failure", async () => {
    let fails = true;
    const rig: ReturnType<typeof boardRig> = boardRig({
      task: (project, id, read) => (read.kind !== "mentions" ? exampleDetails(rig.feed, project, id) : fails ? Promise.reject(new Error("the bridge is down")) : new Promise(() => {})),
    });
    focus = on("task-1");
    await shown(shownAt(1, 9), rig);
    const tabs = () => [...document.querySelectorAll(".tasks__link-tab")].map((tab) => tab.textContent).filter((words) => words?.startsWith("Mentions"));
    expect(tabs()).toEqual(["Mentions ?"]);
    fails = false;
    for (const id of ["task-2", "task-1"]) {
      act(() => present(document.querySelector<HTMLButtonElement>(`.tasks__row-open[data-item-focus="${id}"]`), id).click());
      await flush();
    }
    expect([focus, tabs()]).toEqual([on("task-1"), []]);
  });

  it("comes back from a task opened by a link to that link, focused; Forward opens the task again, and a row opened is a stop too", async () => {
    await shownSaying("After task-2.", "Which one?");
    const key = () => present(document.querySelector<HTMLButtonElement>(".tasks__body .tasks__ref"), "the key in the brief");
    expect([leads("Back"), leads("Forward")]).toEqual([null, null]);
    act(() => key().click());
    await flush();
    expect([focus, leads("Back"), leads("Forward")]).toEqual([on("task-2"), "Back to task-1 · Write the whole brief", null]);

    await walk("Back");
    expect(focus).toEqual(on("task-1"));
    expect(document.activeElement).toBe(key());
    expect([leads("Back"), leads("Forward")]).toEqual([null, "Forward to task-2 · Review the brief"]);
    await walk("Forward");
    expect(focus).toEqual(on("task-2"));

    act(() => rowOpen("Write the whole brief").click());
    await flush();
    expect([focus, leads("Back")]).toEqual([on("task-1"), "Back to task-2 · Review the brief"]);
  });

  it("goes back through tasks opened by a row, a link and the spotlight to each as it was left, the list too, and keeps the way while Tasks is closed", async () => {
    // Five of a card's rows are in view, and an epic of thirty more tasks.
    restoreCard();
    restoreCard = pinListViewport("tasks__detail-body", 200, 440, 40);
    onTestFinished(pinListViewport("palette__list", 400, 640, 34));
    const message = shownWith(3, 5, (tasks) => {
      const under = present(tasks.find((task) => task.head.id === "task-1"), "the epic's task");
      return [...tasks, ...Array.from({ length: 30 }, (_, n) => ({ ...under, head: { ...under.head, id: `task-${100 + n}`, uid: `uid-${100 + n}`, title: `Part ${n}` } }))];
    });
    const { rig } = await shown(message);
    const box = (className: string) => present(document.querySelector<HTMLElement>(`.${className}`), className);
    const [list, card] = [() => box("tasks__list"), () => box("tasks__detail-body")];
    const scroll = (of: HTMLElement, top: number) =>
      act(() => {
        of.scrollTop = top;
        of.dispatchEvent(new Event("scroll"));
      });
    act(() => present(document.querySelector<HTMLElement>(".tasks__list-item .tasks__work"), "the epic's heading").click());
    await flush();
    await press("25 more open");
    scroll(card(), 610);
    scroll(list(), 300);
    const part = present([...document.querySelectorAll<HTMLButtonElement>(".tasks__link-row button[data-task]")].find((link) => link.dataset.task?.startsWith("task-1")), "a part in view");
    const id = present(part.dataset.task, "its key");
    /** Where the part's row stands under the view's top edge: how high the
     * rows over it are is a guess until they are drawn. */
    const partAt = () => {
      const row = present(document.querySelector<HTMLElement>(`.tasks__link-row [data-task="${id}"]`)?.closest<HTMLElement>(".tasks__card-row"), "its row");
      return Number(present(/translateY\((-?[\d.]+)px\)/.exec(row.style.transform), "where it is drawn")[1]) - card().scrollTop;
    };
    const stood = partAt();
    act(() => part.click());
    await flush();
    await flush();
    // Nothing is scrolled on it.
    expect([focus, card().scrollTop]).toEqual([on(id), 0]);
    const beside = list().scrollTop;
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })));
    await flush();
    const field = box("palette__field");
    if (!(field instanceof HTMLInputElement)) throw new Error("the spotlight's field");
    typeInto(field, "4");
    act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
    await flush();
    await flush();
    expect(focus).toEqual(on("task-4"));
    scroll(list(), 0);

    await walk("Back");
    expect([focus, card().scrollTop, list().scrollTop]).toEqual([on(id), 0, beside]);
    // Twice in a hurry, a card is left before it stands: its place is kept.
    act(() => arrow("Back").click());
    act(() => arrow("Forward").click());
    await walk("Back");
    expect([focus, partAt(), list().scrollTop]).toEqual([on("task-6"), stood, 300]);
    expect(document.activeElement?.getAttribute("data-task")).toBe(id);
    expect(leads("Forward")).toContain(`Forward to ${id}`);

    // The return is spent: the list drawn anew shows the open row.
    scroll(list(), 900);
    await press("Expand");
    await press("Expand");
    expect(list().scrollTop).not.toBe(300);
    // As a browser says of it a frame later.
    scroll(list(), list().scrollTop);
    expect(rowOpens().some((row) => row.getAttribute("aria-pressed") === "true")).toBe(true);

    // Closed and opened from its row, it is at its top and opens by itself.
    escapeOn();
    await flush();
    scroll(list(), 900);
    act(() => rowOpen("Ship the docs").click());
    await flush();
    await flush();
    expect([card().scrollTop, buttons().some((one) => one.textContent === "25 more open")]).toEqual([0, true]);

    act(() => root.unmount());
    root = createRoot(host);
    focus = null;
    mount(rig)();
    await flush();
    scroll(list(), 900);
    act(() => rowOpen("Another's task").click());
    await flush();
    expect(leads("Back")).toBe("Back to task-6 · Ship the docs");
  });

  it("shows the parents over the title: one opens by a press and Back returns to it, the path as it was; a step beside is a step of the walk", async () => {
    // Three over task-1 and two more under its nearest.
    const message = shownWith(3, 5, (tasks) => {
      const [work, epic] = ["task-1", "task-6"].map((id) => present(tasks.find((task) => task.head.id === id), id));
      const as = (from: typeof work, n: number, title: string, under: string | null) => ({ head: { ...from.head, id: `task-${n}`, uid: `uid-${n}`, title }, facts: { ...from.facts, epic: under } });
      return [
        ...tasks.map((task) => (task === work ? { ...task, facts: { ...task.facts, epic: "task-52" } } : task)),
        as(epic, 50, "The topmost", null),
        as(epic, 51, "The middle", "task-50"),
        as(epic, 52, "The nearest", "task-51"),
        as(work, 53, "The second part", "task-52"),
        as(work, 54, "The third part", "task-52"),
      ];
    });
    focus = on("task-1");
    await shown(message);
    const parents = () => [...document.querySelectorAll<HTMLElement>(".tasks__path [data-task]")].map((one) => one.dataset.task);
    const step = async (way: "Previous" | "Next") => {
      act(() => present(document.querySelector<HTMLButtonElement>(`.tasks__path button[aria-label^="${way}"]`), way).click());
      await flush();
      await flush();
    };
    expect(parents()).toEqual(["task-50", "task-52"]);
    const more = button("1 more");
    act(() => more.focus());
    act(() => more.click());
    expect(parents()).toEqual(["task-50", "task-51", "task-52"]);
    expect([document.activeElement, more.textContent]).toEqual([more, "Show less"]);

    act(() => present(document.querySelector<HTMLButtonElement>('.tasks__path [data-task="task-51"]'), "the middle parent").click());
    await flush();
    await flush();
    expect([focus, parents()]).toEqual([on("task-51"), ["task-50"]]);
    const seen = vi.spyOn(Element.prototype, "scrollIntoView");
    onTestFinished(() => seen.mockRestore());
    await walk("Back");
    expect([focus, parents()]).toEqual([on("task-1"), ["task-50", "task-51", "task-52"]]);
    expect(document.activeElement?.getAttribute("data-task")).toBe("task-51");
    // A long path scrolls by itself, and shows it.
    expect(seen.mock.contexts).toEqual([document.activeElement]);

    // Folded for another task, and the two steps are one stop.
    await step("Next");
    expect(parents()).toEqual(["task-50", "task-52"]);
    const second = focus;
    await step("Next");
    expect([second, focus]).toEqual([on("task-53"), on("task-54")]);
    expect(leads("Back")).toBe("Back to task-1 · Write the whole brief");
    await step("Previous");
    expect(focus).toEqual(on("task-53"));
  });

  it("comes back into a run of edits left open, to the link inside it", async () => {
    const edit = (at: number, change: LogChange["change"]): LogChange => ({ at, by: { kind: "role", address: "lead" }, change });
    await shownSaying("Brief", "Said", () => [
      edit(2_000, { kind: "title", was: "Old", now: "x" }),
      edit(3_000, { kind: "blockedBy", was: [], now: ["task-2"] }),
      edit(4_000, { kind: "title", was: "x", now: "y" }),
    ]);
    await press("Activity");
    await press("made 3 changes");
    const link = () => document.querySelector<HTMLButtonElement>(".tasks__log--held .tasks__ref");
    act(() => present(link(), "the key in the run").click());
    await flush();
    expect(focus).toEqual(on("task-2"));
    const moved = vi.spyOn(Element.prototype, "scrollIntoView");
    onTestFinished(() => moved.mockRestore());
    await walk("Back");
    expect(button("made 3 changes").getAttribute("aria-expanded")).toBe("true");
    expect(document.activeElement).toBe(present(link(), "the key in the run"));
    // The card stands where it was left, wherever on it the link is.
    expect(moved).not.toHaveBeenCalled();
  });

  it("follows a link to another team's task, whose board it shows, and comes back to the first team's", async () => {
    focus = on("task-1");
    await shown(shownWith(1, 9, (tasks) => tasks.map((task) => (task.head.id === "task-2" ? { ...task, head: { ...task.head, teamId: "team-2" } } : task))));
    expect(teamPicked()).toBe("api");
    // Not open by itself: it is on the way back, for the link is in it.
    await press("Unblocks 1");
    act(() => present(document.querySelector<HTMLButtonElement>('.tasks__detail [data-task="task-2"]'), "a link to task-2").click());
    await flush();
    expect([focus, teamPicked()]).toEqual([on("task-2"), "web"]);
    await walk("Back");
    expect([focus, teamPicked()]).toEqual([on("task-1"), "api"]);
    expect(document.activeElement?.getAttribute("data-task")).toBe("task-2");
  });

  it.each<{ who: string; takes(): HTMLElement }>([
    {
      who: "is typing",
      takes: () => {
        const field = present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field");
        act(() => field.focus());
        return field;
      },
    },
    {
      who: "opened a menu",
      takes: () => {
        act(() => present(document.querySelector<HTMLButtonElement>(".tasks__detail-menu button, button.tasks__detail-menu"), "the task's menu").click());
        return present(document.querySelector<HTMLElement>('[role="menuitem"]'), "the menu's first");
      },
    },
  ])("does not take the focus of one who $who by the time the card come back to is read", async ({ takes }) => {
    await shownSaying("After task-2.", "Which one?");
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__body .tasks__ref"), "the key in the brief").click());
    await flush();
    act(() => arrow("Back").click());
    expect(document.querySelector(".tasks__body")).toBeNull();
    const taken = takes();
    expect(document.activeElement).toBe(taken);
    await flush();
    await flush();
    expect(document.querySelector(".tasks__body .tasks__ref")).not.toBeNull();
    expect(document.activeElement).toBe(taken);
  });

  it("previews a review reply with its task link and sends the exact Markdown draft", async () => {
    focus = on("task-1");
    const { rig } = await shown(shownAt(1, 9));
    const field = present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field");
    const language = present(document.querySelector<HTMLInputElement>('input[aria-label="Code language"]'), "the code language");
    const prose = "    **urgent** task-2 · Уточните ожидаемый результат для этого вызова.\n";
    const code = 'find(["ATLAS"], "atlas")';
    typeInto(field, prose + code + "\n  ");
    field.setSelectionRange(prose.length, prose.length + code.length);
    typeInto(language, "ts");
    act(() => button("Code block").click());
    const draft = prose + "```ts\n" + code + "\n```\n  ";
    expect(field.value).toBe(draft);
    act(() => button("Preview").click());
    await flush();
    const preview = present(document.querySelector('[role="region"][aria-label="Preview"]'), "the preview");
    expect(preview.querySelector("strong")?.textContent).toBe("urgent");
    expect(preview.querySelector(".tasks__ref")?.textContent).toContain("task-2");
    expect(preview.querySelector("pre code.language-ts")?.textContent).toBe(code);
    act(() => button("Preview").click());
    expect(field.value.slice(field.selectionStart, field.selectionEnd)).toBe(code);
    act(() => button("Comment").click());
    await flush();
    expect(lastOf(rig.intents)).toMatchObject({ id: "task-1", changes: [{ kind: "comment", body: draft }] });
  });

  it("keeps a comment being written while Tasks is closed", async () => {
    focus = on("task-1");
    const { rig } = await shown(shownAt(1, 9));
    const field = () => present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field");
    typeInto(field(), "The second, as ");
    act(() => root.unmount());
    root = createRoot(host);
    mount(rig)();
    await flush();
    expect(field().value).toBe("The second, as ");
  });

  it("text typed while a comment is being sent is not lost when the send lands", async () => {
    const sent = heldIntent(appliedAs(null));
    const rig = boardRig({ intent: sent.intent });
    const { publish } = await shown(shownAt(1, 3), rig);
    act(() => rowOpens()[0].click());
    await flush();
    const composer = () => present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]'), "the comment field");
    // The board's answer is held: the send is out, the person keeps typing.
    typeInto(composer(), "first");
    await flush();
    act(() => button("Comment").click());
    await flush();
    expect(button("Comment").disabled).toBe(true);
    typeInto(composer(), "second, typed meanwhile");
    sent.release();
    await flush();
    await flush();
    publish(heardDelta(1, 3));
    await flush();
    expect(rig.intents).toEqual([{ kind: "change", expectedAssignmentV: 0, id: "task-1", changes: [{ kind: "comment", body: "first" }] }]);
    expect(composer().value).toBe("second, typed meanwhile");
    expect(button("Comment").disabled).toBe(false);
  });

  it("a row's title and the panel's title stand whole, and so does a blocker's", async () => {
    focus = on("task-2");
    await shown(shownAt(1, 9));
    // A row grows a line for each line its title wraps to: never clamped.
    const titles = Array.from(document.querySelectorAll(".tasks__list .tasks__row-title"));
    expect(titles.length).toBeGreaterThan(0);
    expect(titles.some((t) => t.classList.contains("kd-one-line") || t.classList.contains("kd-two-lines"))).toBe(false);
    // The panel is where the whole title is read: never clamped.
    expect(document.querySelector('aside[aria-label="Task task-2"] .tasks__detail-title')?.classList.contains("kd-two-lines")).toBe(false);
    const title = present(document.querySelector('aside[aria-label="Task task-2"] .tasks__link-row .tasks__row-title'), "the blocker's title");
    expect([title.textContent, title.classList.contains("kd-one-line")]).toEqual(["Write the whole brief", false]);
  });

  it("the open task's tags say a task and an artifact whole: a label alone keeps to one line", async () => {
    settingsStore.current = { ...DEFAULT_SETTINGS, artifacts: true };
    registry.rows = [{ id: "kd-tasks", title: "KeepDeck Tasks" }];
    focus = on("task-2");
    await shown(shownWith(1, 9, (tasks) => tasks.map((task) => ({ ...task, head: { ...task.head, labels: ["docs"], artifacts: ["kd-tasks"], blockedBy: ["task-1"] }, facts: { ...task.facts, copies: ["task-1"] } }))));
    await flush();
    const words = Array.from(document.querySelectorAll<HTMLElement>('aside[aria-label="Task task-2"] .tasks__chips .kd-tag')).map((tag) => {
      const words = tag.querySelector<HTMLElement>(".tasks__link") ?? tag;
      return [words.textContent, tag.querySelector(".kd-one-line, .kd-two-lines") !== null];
    });
    expect(words).toEqual([["docs×", true], ["task-1 · Write the whole brief", false], ["KeepDeck Tasks", false]]);
    // A label cut short says itself whole under the pointer.
    expect(document.querySelector<HTMLElement>(".tasks__label--edit .kd-one-line")?.title).toBe("docs");
  });

  it("offers the team filter with a single team", async () => {
    const [project] = teamedProjects();
    await shown(shownAt(1, 5), boardRig(), { ...project, teams: [present(project.teams, "the project's teams")[0]] });
    expect(teamPicked()).toBe("api");
  });

  it("tells beside a task under way what its agent does, as it does it, and leads to its pane", async () => {
    statusTracker.registerNormalizer("claude", () => ({ kind: "turn-start", at: 1 }));
    focus = on("task-4");
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version));
    const card = () => present(document.querySelector(".tasks__holding"), "who has it");
    expect(card().querySelector(".tasks__holder-state")?.textContent?.trim()).toBe("quiet");
    act(() => statusTracker.report("pane-2", { agent: "claude" }));
    expect(card().querySelector(".tasks__holder-state")?.textContent?.trim()).toBe("working");
    expect(document.querySelectorAll(".tasks__row .team-dot--working")).toHaveLength(1);
    // The word is the way there with the arrow: one button, named by both,
    // its tip its only one; the holder's own menu is no part of it.
    const [holder, way, ...more] = [...card().querySelectorAll("button")];
    expect([holder.textContent, way.getAttribute("aria-label"), more]).toEqual(["impl-1", "impl-1's agent is working. Go to impl-1's pane", []]);
    expect(card().querySelectorAll("[title*='agent']")).toHaveLength(0);
    act(() => present(card().querySelector<HTMLElement>(".tasks__holder-state"), "the word").click());
    expect(panes.goTo).toHaveBeenCalledExactlyOnceWith("ws-1", "pane-2");
    expect(document.querySelector(".palette__list")).toBeNull();
  });

  it("tells in plain words of a holder with no pane to go to", async () => {
    const [project] = teamedProjects();
    focus = on("task-4");
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version), boardRig(), { ...project, panes: project.panes.filter((pane) => pane.id !== "pane-2") });
    const state = present(document.querySelector<HTMLElement>(".tasks__holding .tasks__holder-state"), "how its holder stands");
    expect([state.textContent?.trim(), state.title, state.closest("button")]).toEqual(["not on the team", "No impl-1 on the team", null]);
    expect(document.querySelectorAll(".tasks__holding button")).toHaveLength(1);
  });

  it("tells beside a task whose agent is down how it stands, whatever the agent said last", async () => {
    machine.down = "pane-2";
    onTestFinished(() => void (machine.down = null));
    statusTracker.registerNormalizer("claude", () => ({ kind: "turn-start", at: 1 }));
    focus = on("task-4");
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version));
    act(() => statusTracker.report("pane-2", { agent: "claude" }));
    expect(document.querySelector(".tasks__holding .tasks__holder-state")?.textContent?.trim()).toBe("has exited");
    expect(document.querySelectorAll(".tasks__row .team-dot--working")).toHaveLength(0);
  });

  it("leads to no pane while a question of the app stands over it", async () => {
    canClose = false;
    focus = on("task-4");
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version));
    const way = present(document.querySelector<HTMLElement>(".tasks__holding .tasks__holder-state"), "what its agent does").closest("button");
    expect([way?.disabled, way?.textContent?.trim()]).toEqual([true, "quiet"]);
  });

  it("comes back to a card left wide with the keyboard in it", async () => {
    const rig = boardRig();
    rig.access.memory.leftPlace("ws-1").keep({ shown: { kind: "team", id: "team-1" }, teamId: "team-1", taskId: "task-4", wide: true, query: NO_QUERY });
    await shown(shownAt(LAST_LIFE.life, LAST_LIFE.version), rig);
    expect(document.querySelector(".tasks__list")).toBeNull();
    expect(document.activeElement?.className).toBe("tasks__detail-body");
  });

  it("walks the ladder: no project, the boards not open, an empty board", async () => {
    await shown(shownAt(1, 1), boardRig(), null);
    expect(text()).toContain("No project open");
    act(() => root.unmount());
    root = createRoot(host);
    // On the way; then refused, with the reason and no wait.
    mount(boardRig())();
    await flush();
    expect(text()).toContain(LADDER_WORDS.opening.title);
    act(() => tasksEnableStatus.record({ ok: false, desired: true, detail: "no home folder" }));
    expect(text()).toContain("no home folder");
    expect(text()).not.toContain(LADDER_WORDS.opening.title);
    expect(text()).not.toContain(LADDER_WORDS.loading.title);
    expect(text()).not.toContain("Nothing on the board yet");
    act(() => tasksEnableStatus.record({ ok: true, desired: true, detail: null }));
    act(() => root.unmount());
    root = createRoot(host);
    await shown(shownAt(1, 1));
    expect(text()).toContain("Nothing on the board yet");
    expect(text()).toContain("You can assign a team later");
  });
});
