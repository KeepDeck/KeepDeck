import { describe, expect, it } from "vitest";
import type { PaneLaunch, PaneSink, PaneSpawnSpec } from "./ptyManager";
import { createPtyManager } from "./ptyManager";
import { createSessionDoor, exitEvent } from "./ptyManager.testSupport";

const LAUNCH: PaneLaunch = { permit: 1, owner: { kind: "pane", pane: "pane-1" } };
const PANE: PaneSpawnSpec = { command: "claude", cols: 80, rows: 24, mode: "pane" };

/** A view's ears, as what it heard in order. */
function ears() {
  const heard: string[] = [];
  const sink: PaneSink = {
    onExit: (code) => heard.push(`exit ${String(code)}`),
    onSpawnError: () => heard.push("spawn error"),
    onReady: () => heard.push("ready"),
    onLaunched: () => heard.push("launched"),
  };
  return { sink, heard };
}

/** Let the spawn's answer reach the registry. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/**
 * A Pane session's program speaks to its terminal in the window's core,
 * never to the page: the registry hears that it spoke from the terminal's
 * own word, by session — and says whose pane a session is.
 */
describe("the session registry, as the machine launches", () => {
  it("announces each process once before opening it, including restarts without history", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    const seen: [string, number][] = [];
    const stop = registry.onStarting((id) => seen.push([id, door.spawns.length]));
    registry.acquire("pane-1", PANE, LAUNCH);
    registry.acquire("pane-1", PANE, LAUNCH);
    await registry.close("pane-1");
    registry.acquire("pane-1", PANE, LAUNCH);
    stop();
    registry.acquire("pane-2", PANE, LAUNCH);
    expect(seen).toEqual([["pane-1", 0], ["pane-1", 1]]);
    await registry.close("pane-1");
    await registry.close("pane-2");
  });

  it("hands the model asked for and the one the plan names to the door, neither for the other", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    const modelChoice = { id: "asked" };
    const modelDelivery = { choice: { id: "said", effort: "low" }, via: "process" as const };
    registry.acquire("pane-1", { ...PANE, modelChoice, modelDelivery }, LAUNCH);
    registry.acquire("pane-2", PANE, LAUNCH);
    expect(door.spawns[0].opts).toMatchObject({ modelChoice, modelDelivery });
    expect(door.spawns[1].opts).not.toHaveProperty("modelChoice");
    expect(door.spawns[1].opts).not.toHaveProperty("modelDelivery");
    await registry.close("pane-1");
    await registry.close("pane-2");
  });

  it("keeps the machine's open with the session it launched, until the pane lets it go", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    registry.acquire("pane-1", PANE, LAUNCH);
    expect(registry.opened("pane-1")).toBeNull();
    await registry.close("pane-1");
    registry.acquire("pane-1", PANE, { ...LAUNCH, open: { op: 7, index: 1 } });
    expect(registry.opened("pane-1")).toEqual({ op: 7, index: 1 });
    door.spawns[1].onEvent(exitEvent(0));
    expect(registry.opened("pane-1")).toEqual({ op: 7, index: 1 });
    await registry.close("pane-1");
    expect(registry.opened("pane-1")).toBeNull();
  });
});

describe("the session registry, told by the terminals", () => {
  it("counts a pane launched once its session's terminal says its program spoke, and tells its view once", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    const view = ears();
    registry.attach("pane-1", view.sink);
    registry.acquire("pane-1", PANE, LAUNCH);
    const session = door.makeSession();
    door.spawns[0].resolve(session);
    await settle();
    expect(registry.state("pane-1")).toEqual({ kind: "live", session: session.id });
    expect(registry.isLaunched("pane-1")).toBe(false);
    registry.launched(session.id);
    registry.launched(session.id);
    expect(registry.isLaunched("pane-1")).toBe(true);
    expect(view.heard).toEqual(["ready", "launched"]);
  });

  it("keeps the word of a program that spoke before the spawn's answer was in", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    const view = ears();
    registry.attach("pane-1", view.sink);
    registry.acquire("pane-1", PANE, LAUNCH);
    const session = door.makeSession();
    registry.acquire("pane-2", PANE, LAUNCH);
    door.spawns[1].resolve(door.makeSession());
    await settle();
    registry.subscribe((id) => {
      if (id === "pane-1" && registry.paneOf(session.id) === id) void registry.close("pane-2");
    });
    registry.launched(session.id);
    expect(registry.isLaunched("pane-1")).toBe(false);
    door.spawns[0].resolve(session);
    await settle();
    expect(registry.state("pane-2").kind).toBe("none");
    expect(registry.isLaunched("pane-1")).toBe(true);
    expect(view.heard).toEqual(["ready", "launched"]);
  });

  it("forgets the word of a session no pane's spawn named once none is out: it was no pane's", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    registry.acquire("pane-1", PANE, LAUNCH);
    const paneSession = door.makeSession();
    // A plugin's terminal speaks while the pane's spawn is out.
    const pluginSession = door.makeSession();
    registry.launched(pluginSession.id);
    door.spawns[0].resolve(paneSession);
    await settle();
    // A later spawn answering with that id (none ever does, ids are never
    // reused) finds nothing kept of it.
    registry.acquire("pane-2", PANE, LAUNCH);
    door.spawns[1].resolve(pluginSession);
    await settle();
    expect(registry.isLaunched("pane-2")).toBe(false);
  });

  it("says whose pane a session is, and keeps the session of an exited program with its terminal", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    registry.acquire("pane-1", PANE, LAUNCH);
    const session = door.makeSession();
    door.spawns[0].resolve(session);
    await settle();
    expect(registry.paneOf(session.id)).toBe("pane-1");
    expect(registry.paneOf(session.id + 1)).toBeNull();
    door.spawns[0].onEvent(exitEvent(3));
    expect(registry.state("pane-1")).toEqual({ kind: "exited", code: 3, session: session.id });
    expect(registry.paneOf(session.id)).toBe("pane-1");
    await registry.close("pane-1");
    expect(registry.paneOf(session.id)).toBeNull();
  });

  it("tells nothing of a closed pane's program speaking", async () => {
    const door = createSessionDoor();
    const registry = createPtyManager(door.open);
    const view = ears();
    registry.attach("pane-1", view.sink);
    registry.acquire("pane-1", PANE, LAUNCH);
    const session = door.makeSession();
    door.spawns[0].resolve(session);
    await settle();
    void registry.close("pane-1");
    registry.launched(session.id);
    expect(registry.isLaunched("pane-1")).toBe(false);
    expect(view.heard).not.toContain("launched");
  });
});
