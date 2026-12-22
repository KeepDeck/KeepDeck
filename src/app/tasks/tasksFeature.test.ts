import { describe, expect, it, vi } from "vitest";
import { createCommandRegistry } from "../../domain/commands";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { Enabling } from "../../ipc/generated/tasks/Enabling";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { HeldBoard, Landed } from "../../presentation/tasks/boardView";
import { enablingWords } from "../../presentation/tasks/boardWords";
import { heldAt } from "../../presentation/tasks/published.test-support";
import { createEnableStatus } from "../enableStatus";
import { createTasksFeature } from "./tasksFeature";
import { teamedWorkspaces } from "./testSupport";

// The feature on the page is the toggle: the policy that turns the boards'
// machines on and off, the feed it tells, the commands it registers, and
// what the feed hears told to the person. What the boards do on and off —
// what an Off waits for, what a closing workspace drops — is the machines'.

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

/** A door no test here goes through. */
const unasked = () => Promise.reject(new Error("the boards' doors are not asked here"));

function setup() {
  const status = createEnableStatus();
  // Unknown until the settings load, as at boot: the policy waits for a value.
  let tasks: boolean | null = null;
  let socket = true;
  const settingsListeners = new Set<() => void>();
  const socketListeners = new Set<() => void>();
  /** Enable/disable calls, each waiting on its own gate, in order. */
  const calls: { kind: "enable" | "disable"; gate: ReturnType<typeof gate>; settled: boolean }[] = [];
  const backend = (kind: "enable" | "disable") => {
    const g = gate();
    calls.push({ kind, gate: g, settled: false });
    return g.promise;
  };
  const registry = createCommandRegistry();
  const announced: { landed: Landed; board: HeldBoard | null }[] = [];
  const channel: { send: ((message: Published) => void) | null; subscribed: number } = { send: null, subscribed: 0 };
  const feature = createTasksFeature({
    registry,
    workspaces: teamedWorkspaces,
    // What the commands ask is not this owner's to test: only when they exist.
    doors: { read: unasked, find: unasked, intent: unasked, task: unasked, newBlockers: unasked, search: unasked, measure: unasked, measureLabel: unasked, status: unasked, restoreBackup: unasked, startEmpty: unasked },
    channel: {
      subscribe: (onPublished) => {
        channel.subscribed += 1;
        channel.send = onPublished;
        return Promise.resolve();
      },
      open: () => Promise.resolve(1),
      warn: vi.fn(),
    },
    settings: {
      tasks: () => tasks,
      subscribe: (l) => {
        settingsListeners.add(l);
        return () => settingsListeners.delete(l);
      },
    },
    socket: {
      up: () => socket,
      subscribe: (l) => {
        socketListeners.add(l);
        return () => socketListeners.delete(l);
      },
    },
    boards: { enable: () => backend("enable"), disable: () => backend("disable") },
    announce: (landed, board) => announced.push({ landed, board }),
    status,
  });
  const settle = async (outcome: "through" | { refused: unknown }) => {
    const call = calls.find((c) => !c.settled);
    if (!call) throw new Error("no backend call waiting");
    call.settled = true;
    if (outcome === "through") call.gate.resolve();
    else call.gate.reject(outcome.refused);
    await flush();
    await flush();
  };
  return {
    feature,
    registry,
    announced,
    calls,
    channel,
    status,
    /** Flip the setting without yielding — for changes within one turn. */
    setTasksSync(next: boolean | null) {
      tasks = next;
      for (const l of [...settingsListeners]) l();
    },
    /** Flip the setting and let the policy's chain reach the backend. */
    async setTasks(next: boolean | null) {
      tasks = next;
      for (const l of [...settingsListeners]) l();
      await flush();
    },
    setSocket(next: boolean) {
      socket = next;
      for (const l of [...socketListeners]) l();
    },
    /** Settle the oldest unsettled backend call: it goes through. */
    settleNext: () => settle("through"),
    /** The oldest unsettled backend call fails. */
    failNext: () => settle({ refused: new Error("the boards refused") }),
    /** The oldest unsettled backend call is refused with `thrown`. */
    refuseNext: (thrown: unknown) => settle({ refused: thrown }),
  };
}

const kinds = (h: ReturnType<typeof setup>) => h.calls.map((c) => c.kind);

describe("createTasksFeature", () => {
  it("subscribes once for the page's life, turns the feed on once the boards answered, and the commands only with the socket", async () => {
    const h = setup();
    expect(h.channel.subscribed).toBe(1);
    expect(h.feature.access.feed.on()).toBe(false);
    await h.setTasks(true);
    expect(kinds(h)).toEqual(["enable"]);
    expect(h.feature.access.feed.on()).toBe(false);
    expect(h.registry.has("task.create")).toBe(false);
    await h.settleNext();
    expect(h.feature.access.feed.on()).toBe(true);
    expect(h.registry.has("task.create")).toBe(true);
    h.setSocket(false);
    expect(h.registry.has("task.create")).toBe(false);
    expect(h.feature.access.feed.on()).toBe(true);
    h.setSocket(true);
    expect(h.registry.has("task.create")).toBe(true);
    // Off takes the commands down at once; the feed goes off once the
    // boards have let go.
    await h.setTasks(false);
    expect(h.registry.has("task.create")).toBe(false);
    expect(h.feature.access.feed.on()).toBe(true);
    await h.settleNext();
    expect(h.feature.access.feed.on()).toBe(false);
    expect(h.channel.subscribed).toBe(1);
  });

  it("a call that failed leaves the boards as they were: an On refused stays off, an Off refused stays on", async () => {
    const h = setup();
    await h.setTasks(true);
    await h.failNext();
    expect(h.feature.access.feed.on()).toBe(false);
    expect(h.registry.has("task.create")).toBe(false);
    expect(h.status.last()).toMatchObject({ desired: true, ok: false });
    // The next settings event tries again.
    await h.setTasks(true);
    await h.settleNext();
    expect(h.feature.access.feed.on()).toBe(true);
    await h.setTasks(false);
    await h.failNext();
    expect(h.feature.access.feed.on()).toBe(true);
    expect(h.registry.has("task.create")).toBe(false);
  });

  it("says a coded refusal to go on in presentation's words, and anything else in its own message", async () => {
    const h = setup();
    const held: Enabling = { kind: "claim", refusal: { kind: "held" } };
    await h.setTasks(true);
    await h.refuseNext(held);
    expect(h.status.last()).toEqual({ desired: true, ok: false, detail: enablingWords(held) });
    await h.setTasks(true);
    await h.failNext();
    expect(h.status.last()?.detail).toBe("the boards refused");
  });

  it("a fast Off→On registers nothing on the previous On's answer, though the feed follows every call that went through", async () => {
    const h = setup();
    await h.setTasks(true);
    await h.settleNext();
    await h.setTasks(false);
    await h.setTasks(true);
    expect(kinds(h)).toEqual(["enable", "disable"]);
    expect(h.registry.has("task.create")).toBe(false);
    await h.settleNext(); // the disable lands — for the old value
    expect(h.feature.access.feed.on()).toBe(false);
    expect(h.registry.has("task.create")).toBe(false);
    expect(kinds(h)).toEqual(["enable", "disable", "enable"]);
    await h.settleNext(); // the enable for THIS value lands
    expect(h.feature.access.feed.on()).toBe(true);
    expect(h.registry.has("task.create")).toBe(true);
  });

  it("an unrelated setting moving changes nothing: the same commands, no new call", async () => {
    const h = setup();
    await h.setTasks(true);
    await h.settleNext();
    // The settings feed fires for every setting; the value of ours stands.
    await h.setTasks(true);
    await h.setTasks(true);
    expect(h.registry.has("task.create")).toBe(true);
    expect(kinds(h)).toEqual(["enable"]);
  });

  it("On (still pending) → Off → On: the first enable's answer is not believed for the third generation", async () => {
    const h = setup();
    await h.setTasks(true); // enable #1 out
    await h.setTasks(false); // disable queued behind it
    await h.setTasks(true); // enable #3 queued behind that
    expect(kinds(h)).toEqual(["enable"]);
    await h.settleNext(); // enable #1 lands — for generation 1, not this one
    expect(h.registry.has("task.create")).toBe(false);
    expect(h.feature.access.feed.on()).toBe(true);
    await h.settleNext(); // the disable lands — generation 2
    expect(h.registry.has("task.create")).toBe(false);
    expect(h.feature.access.feed.on()).toBe(false);
    await h.settleNext(); // enable #3 — this generation's
    expect(h.registry.has("task.create")).toBe(true);
    expect(h.feature.access.feed.on()).toBe(true);
  });

  it("On, Off, On in one turn: the first enable carries the first generation and its answer registers nothing", async () => {
    const h = setup();
    // Three changes before any backend call starts.
    h.setTasksSync(true);
    h.setTasksSync(false);
    h.setTasksSync(true);
    await flush();
    expect(kinds(h)).toEqual(["enable"]);
    await h.settleNext(); // enable #1 — queued for generation 1
    expect(h.registry.has("task.create")).toBe(false);
    await h.settleNext(); // the disable
    await h.settleNext(); // enable #3
    expect(h.registry.has("task.create")).toBe(true);
  });

  it("says when the boards were switched, and only then — not at each change of a board", async () => {
    const h = setup();
    const switched = vi.fn();
    h.feature.boards.subscribe(switched);
    for (const message of heard) h.channel.send?.(message);
    expect(switched).not.toHaveBeenCalled();
    await h.setTasks(true);
    await h.settleNext();
    expect(switched).toHaveBeenCalledTimes(1);
    expect(h.feature.boards.on()).toBe(true);
    // An unrelated setting, a failed Off: still on, nothing said.
    await h.setTasks(true);
    await h.setTasks(false);
    await h.failNext();
    expect(switched).toHaveBeenCalledTimes(1);
    // On again over boards that never went off: an On that goes through
    // switches nothing.
    await h.setTasks(true);
    await h.settleNext();
    expect(switched).toHaveBeenCalledTimes(1);
  });

  it("tells what the feed hears, each on its board as it stands once it landed", () => {
    const h = setup();
    for (const message of heard) h.channel.send?.(message);
    const move = h.announced.find(({ landed }) => landed.kind === "delta" && landed.delta.life === 3 && landed.delta.to === 6);
    expect(move?.board).toEqual(heldAt(3, 6).board);
    expect(h.announced.map(({ landed }) => landed.kind)).toContain("board");
  });

  it("dispose takes the commands down, tells nothing more, and turns no board off", async () => {
    const h = setup();
    await h.setTasks(true);
    await h.settleNext();
    h.feature.dispose();
    expect(h.registry.has("task.create")).toBe(false);
    const told = h.announced.length;
    for (const message of heard) h.channel.send?.(message);
    expect(h.announced.length).toBe(told);
    await h.setTasks(false);
    expect(kinds(h)).toEqual(["enable"]);
  });
});
