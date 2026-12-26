import { describe, expect, it, vi } from "vitest";
import { createCommandRegistry } from "../../domain/commands";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { Enabling } from "../../ipc/generated/tasks/Enabling";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { HeldBoard, Landed } from "../../presentation/tasks/boardView";
import { enablingWords, notOpenWords } from "../../presentation/tasks/boardWords";
import { heldAt } from "../../presentation/tasks/published.test-support";
import { createEnableStatus } from "../enableStatus";
import { createTasksFeature } from "./tasksFeature";
import { appliedAs, teamedWorkspaces } from "./testSupport";

// The feature on the page: the boards opened, the feed told of it, the
// commands registered, and what the feed hears told to the person. What a
// board does is its machine's.

/** A promise handed out to be settled by the test — a backend call that
 * takes as long as the test says, and goes through or fails. */
function gate(): { promise: Promise<void>; resolve: () => void; reject: (error: unknown) => void } {
  let resolve!: () => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = () => res();
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** A door the test does not go through. */
const unasked = () => Promise.reject(new Error("the boards' doors are not asked here"));

function setup() {
  const status = createEnableStatus();
  let socket = true;
  const socketListeners = new Set<() => void>();
  /** Calls to open the boards, each waiting on its own gate, in order. */
  const calls: ReturnType<typeof gate>[] = [];
  let settled = 0;
  const intent = vi.fn(() => Promise.resolve(appliedAs(null)));
  const registry = createCommandRegistry();
  const announced: { landed: Landed; board: HeldBoard | null }[] = [];
  const channel: { send: ((message: Published) => void) | null; subscribed: number } = { send: null, subscribed: 0 };
  const feature = createTasksFeature({
    registry,
    workspaces: teamedWorkspaces,
    doors: { read: unasked, find: unasked, intent, task: unasked, newBlockers: unasked, search: unasked, paletteSearch: unasked, measure: unasked, measureLabel: unasked, status: unasked, restoreBackup: unasked, startEmpty: unasked },
    channel: {
      subscribe: (onPublished) => {
        channel.subscribed += 1;
        channel.send = onPublished;
        return Promise.resolve();
      },
      open: () => Promise.resolve(1),
      warn: vi.fn(),
    },
    socket: {
      up: () => socket,
      subscribe: (l) => {
        socketListeners.add(l);
        return () => socketListeners.delete(l);
      },
    },
    enable: () => {
      const call = gate();
      calls.push(call);
      return call.promise;
    },
    announce: (landed, board) => announced.push({ landed, board }),
    status,
  });
  /** The oldest call still waiting answers. */
  const next = () => {
    const call = calls[settled++];
    if (!call) throw new Error("no call to open the boards is waiting");
    return call;
  };
  return {
    feature,
    registry,
    announced,
    calls,
    channel,
    status,
    intent,
    setSocket(up: boolean) {
      socket = up;
      for (const l of [...socketListeners]) l();
    },
    async opens() {
      next().resolve();
      await flush();
    },
    async refused(thrown: unknown) {
      next().reject(thrown);
      await flush();
    },
    /** The lead makes a task. */
    create: () => registry.execute("task.create", { title: "Sort the queue" }, { kind: "external", client: "claude", pane: { id: "pane-1", workspaceId: "ws-1", label: "lead" } }),
  };
}

const HELD: Enabling = { kind: "claim", refusal: { kind: "held" } };

describe("createTasksFeature", () => {
  it("opens the boards once, with the page, and offers the commands while the socket is up", async () => {
    const h = setup();
    expect(h.channel.subscribed).toBe(1);
    expect(h.calls).toHaveLength(1);
    expect(h.feature.access.feed.on()).toBe(false);
    expect(h.registry.has("task.create")).toBe(true);
    await h.opens();
    expect(h.feature.access.feed.on()).toBe(true);
    h.setSocket(false);
    expect(h.registry.has("task.create")).toBe(false);
    h.setSocket(true);
    expect(h.registry.has("task.create")).toBe(true);
    await h.feature.access.open();
    expect(h.calls).toHaveLength(1);
    expect(h.channel.subscribed).toBe(1);
  });

  it("says why the boards did not open: a code in presentation's words, anything else in its own", async () => {
    const h = setup();
    await h.refused(HELD);
    expect(h.feature.access.feed.on()).toBe(false);
    expect(h.status.last()).toEqual({ desired: true, ok: false, detail: enablingWords(HELD) });
    void h.feature.access.open();
    await h.refused(new Error("the bridge is down"));
    expect(h.status.last()?.detail).toBe("the bridge is down");
  });

  it("holds an agent's ask until the boards are open, under the one try there is", async () => {
    const h = setup();
    const made = h.create();
    void h.feature.access.open();
    await flush();
    expect(h.calls).toHaveLength(1);
    expect(h.intent).not.toHaveBeenCalled();
    await h.opens();
    await made;
    expect(h.intent).toHaveBeenCalledTimes(1);
  });

  it("tries again for an agent's ask, and tells it why when the boards still do not open", async () => {
    const h = setup();
    await h.refused(HELD);
    const made = h.create();
    await flush();
    expect(h.calls).toHaveLength(2);
    await h.refused(HELD);
    expect(await made).toMatchObject({ ok: false, error: { message: notOpenWords(enablingWords(HELD)) } });
    expect(h.intent).not.toHaveBeenCalled();
    // The other KeepDeck gone, the next ask opens them.
    const again = h.create();
    await flush();
    await h.opens();
    await again;
    expect(h.intent).toHaveBeenCalledTimes(1);
  });

  it("tells what the feed hears, each on its board as it stands once it landed", () => {
    const h = setup();
    for (const message of heard) h.channel.send?.(message);
    const move = h.announced.find(({ landed }) => landed.kind === "delta" && landed.delta.life === 3 && landed.delta.to === 6);
    expect(move?.board).toEqual(heldAt(3, 6).board);
    expect(h.announced.map(({ landed }) => landed.kind)).toContain("board");
  });

  it("dispose takes the commands down and tells nothing more", async () => {
    const h = setup();
    h.feature.dispose();
    await h.opens();
    expect(h.registry.has("task.create")).toBe(false);
    expect(h.status.last()).toBeNull();
    for (const message of heard) h.channel.send?.(message);
    expect(h.announced).toEqual([]);
  });
});
