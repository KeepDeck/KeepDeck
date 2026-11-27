// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { details, fresh } from "../../ipc/generated/tasks/feedExamples";
import type { Asked } from "../../ipc/generated/tasks/Asked";
import type { Op } from "../../ipc/generated/tasks/Op";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { Task } from "../../ipc/generated/tasks/Task";
import { DEFAULT_SETTINGS, type Settings } from "../../domain/settings";
import { emptyDraft } from "../../presentation/tasks/formDraft";
import { heldAt } from "../../presentation/tasks/published.test-support";
import { refusalWords } from "../../presentation/tasks/refusalWords";
import type { ArtifactsRegistryReadPort } from "../artifacts/registryRead";
import { createBoardFeed } from "./boardFeed";
import { teamedWorkspaces } from "./testSupport";
import { useBoardDialog, type BoardAccess, type BoardDialog } from "./useBoardDialog";

// The dialog's hook over the feed, fed the board's real lives
// (`feedExamples.ts`), its doors doubled at the IPC edge.

const settingsStore = vi.hoisted(() => ({ current: null as Settings | null }));
vi.mock("../useSettings", async () => (await import("../testing")).settingsHooksOver(settingsStore));
vi.mock("../artifacts/useArtifactOpener", () => ({ useArtifactOpener: () => async () => "http://x" }));

const WS = "ws-1";
const artifactReads: ArtifactsRegistryReadPort = { list: async () => [], versions: async () => [] };
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** The Board a page subscribing at `(life, version)` is shown first. */
function shownAt(life: number, version: number): Published {
  const entry = fresh.find((one) => one.life === life && one.version === version);
  if (!entry) throw new Error(`no board shown at ${life}@${version}`);
  return entry.board;
}

/** Task-1's view at 1@9. */
function taskOneAt9() {
  const view = heldAt(1, 9).snapshot.tasks.find((task) => task.head.id === "task-1");
  if (!view) throw new Error("task-1 at 1@9");
  return view;
}

/** A task as an intent's answer holds it, made from task-1's view at 1@9. */
function touched(id: string): Task {
  return { ...taskOneAt9().head, id, body: "", briefs: [], comments: [], log: [] };
}

const applied = (made?: string): Asked => ({
  kind: "applied",
  rev: 1,
  storeRev: 1,
  unsaved: null,
  retrying: true,
  tasks: made === undefined ? [] : [{ task: touched(made), changed: [], heldBy: null }],
  notCarried: [],
});

let host: HTMLDivElement;
let root: Root;
let shown: BoardDialog | null;
let focus: string | null;

beforeEach(() => {
  settingsStore.current = DEFAULT_SETTINGS;
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  shown = null;
  focus = null;
});
afterEach(() => {
  act(() => root.unmount());
});

/** The feed, its channel, the doors' asks, and the dialog's hook mounted on
 * ws-1 over them. */
function mounted(answer: (op: Op) => Promise<Asked> = async () => applied()) {
  const channel: { send: ((message: Published) => void) | null } = { send: null };
  const opens: string[] = [];
  const feed = createBoardFeed({
    subscribe: (onPublished) => {
      channel.send = onPublished;
      return Promise.resolve();
    },
    open: (ws) => {
      opens.push(ws);
      return Promise.resolve(1);
    },
    warn: vi.fn(),
  });
  void feed.start();
  const intents: { source: unknown; actor: unknown; roster: string[]; op: Op }[] = [];
  const reads: { id: string; read: PageRead }[] = [];
  const warn = vi.fn();
  const access: BoardAccess = {
    feed,
    doors: {
      intent: (source, actor, roster, op) => {
        intents.push({ source, actor, roster, op });
        return answer(op);
      },
      task: (_ws, id, read) => {
        reads.push({ id, read });
        if (read.kind !== "details") return new Promise(() => {});
        const task = details.find((one) => one.life === 1 && one.version === 9 && one.task.id === id)?.task;
        return task ? Promise.resolve({ life: 1, version: 9, rev: null, answer: { kind: "details", task } }) : new Promise(() => {});
      },
    },
    warn,
  };
  const workspace = teamedWorkspaces()[0];
  function Probe() {
    shown = useBoardDialog(
      access,
      workspace,
      null,
      focus,
      (id) => {
        focus = id;
        render();
      },
      vi.fn(),
      1_000,
      artifactReads,
      { folded: [], onChange: vi.fn() },
    );
    return null;
  }
  const render = () => act(() => root.render(createElement(Probe)));
  const send = (message: Published) => act(() => channel.send?.(message));
  render();
  return { feed, send, opens, intents, reads, warn, render };
}

const dialog = (): BoardDialog => {
  if (shown === null) throw new Error("the hook is not mounted");
  return shown;
};

describe("the board dialog over the feed", () => {
  it("shows the board the feed holds, opening it while the boards are on and the dialog shows it", async () => {
    const { feed, send, opens } = mounted();
    expect(opens).toEqual([]);
    expect(dialog().ladder).toEqual({ kind: "loading" });
    act(() => feed.switched(true));
    expect(opens).toEqual([WS]);
    send(shownAt(1, 9));
    expect(dialog().ladder).toEqual({ kind: "board" });
    expect(dialog().teamId).toBe("team-1");
    expect(dialog().listItems.some((item) => item.kind === "row" && item.key === "task-1")).toBe(true);
    // Shown no more, it is not opened at the next turn-on.
    act(() => root.unmount());
    root = createRoot(host);
    act(() => feed.switched(false));
    act(() => feed.switched(true));
    expect(opens).toEqual([WS]);
    await settle();
  });

  it("asks every act as the person, on the team on screen, and says a refusal until an act lands", async () => {
    const refusal = { kind: "blank", field: "title" } as const;
    let refuse = true;
    const { feed, send, intents } = mounted(async () => (refuse ? { kind: "refused", refusal } : applied()));
    act(() => feed.switched(true));
    send(shownAt(1, 9));
    let taken: boolean | undefined;
    await act(async () => {
      taken = await dialog().rename("task-1", "");
    });
    expect(taken).toBe(false);
    expect(intents[0]).toEqual({
      source: { workspace: WS },
      actor: { kind: "user" },
      roster: ["lead", "impl-1", "impl-2"],
      op: { kind: "change", id: "task-1", changes: [{ kind: "title", to: "" }] },
    });
    expect(dialog().error).toBe(refusalWords(refusal));
    refuse = false;
    await act(async () => {
      dialog().move("task-1", "in-progress");
      await Promise.resolve();
    });
    await settle();
    expect(intents[1]?.op).toEqual({ kind: "change", id: "task-1", changes: [{ kind: "status", to: "in-progress" }] });
    expect(dialog().error).toBeNull();
  });

  it("opens the copy it made and the task it created, and closes the panel on a handover", async () => {
    const { feed, send, intents } = mounted(async (op) => applied(op.kind === "duplicate" ? "task-9" : op.kind === "create" ? "task-10" : undefined));
    act(() => feed.switched(true));
    send(shownAt(1, 9));
    act(() => dialog().duplicate("task-1"));
    await settle();
    expect(intents[0]?.op).toMatchObject({ kind: "duplicate", id: "task-1" });
    expect(focus).toBe("task-9");
    await act(async () => {
      await dialog().create({ ...emptyDraft("normal"), title: "Ship it" });
    });
    expect(intents[1]?.op).toMatchObject({
      kind: "create",
      task: { title: "Ship it", body: "", assignee: null, priority: "normal", status: "todo", kind: "task", teamId: "team-1" },
    });
    expect(focus).toBe("task-10");
    act(() => dialog().transfer("task-1", "team-2"));
    await settle();
    expect(intents[2]?.op).toEqual({
      kind: "transfer",
      id: "task-1",
      teams: { from: { id: "team-1", name: "api" }, to: { id: "team-2", name: "web" } },
    });
    expect(focus).toBeNull();
  });

  it("drags a row to where the board says the person may move it", () => {
    const { feed, send } = mounted();
    act(() => feed.switched(true));
    send(shownAt(1, 9));
    const { moves } = taskOneAt9().facts;
    expect(moves.length).toBeGreaterThan(1);
    act(() => dialog().armDrag("task-1", 0, 0, { width: 100, offsetX: 0, offsetY: 0 }));
    act(() => window.dispatchEvent(new PointerEvent("pointermove", { clientX: 40, clientY: 40 })));
    const drag = dialog().drag;
    expect(drag.kind).toBe("dragging");
    expect(drag.kind === "dragging" ? [...drag.targets] : null).toEqual(moves);
  });

  it("reads the open task's details through the board's door", async () => {
    focus = "task-1";
    const { feed, send, reads, render } = mounted();
    act(() => feed.switched(true));
    send(shownAt(1, 9));
    render();
    await settle();
    expect(reads.filter((one) => one.read.kind === "details").map((one) => one.id)).toEqual(["task-1"]);
    const body = details.find((one) => one.life === 1 && one.version === 9 && one.task.id === "task-1")?.task.body;
    expect(dialog().detail?.id).toBe("task-1");
    expect(JSON.stringify(dialog().detail)).toContain(JSON.stringify(body).slice(1, -1));
  });

  it("says an intent whose door threw as one that may have been done, and logs why", async () => {
    const { feed, send, warn } = mounted(() => Promise.reject(new Error("the bridge is gone")));
    act(() => feed.switched(true));
    send(shownAt(1, 9));
    await act(async () => {
      await dialog().comment("task-1", "hi");
    });
    expect(dialog().error).toContain("it may have been done");
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the bridge is gone"));
  });
});
