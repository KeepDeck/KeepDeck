import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { POLL_MS } from "../resources/keepdeck-plugin/foreground.js";
import { watchNewSession } from "../resources/keepdeck-plugin/new-session.js";

/**
 * The user's `/new` and `/clear`, heard in opencode's TUI (new-session.js).
 * The entries are as `keymap.commands()` of opencode 2.6.4 lists them.
 */
const OWN = [
  { id: "session.new", title: "New session", group: "Session", palette: true, slash: { name: "new" }, suggested: true, bind: false, run: () => {} },
  { id: "session.clear", title: "Clear session", group: "Session", palette: true, slash: { name: "clear" }, bind: false, run: () => {} },
];
interface Command {
  id: string;
  run: () => unknown;
  suggested?: boolean;
}
interface Layer {
  mode: string;
  priority: number;
  commands: Command[];
}

const setup = ({ listed = [...OWN] as unknown[], ui }: { listed?: unknown[]; ui?: unknown } = {}) => {
  let page: unknown = { type: "session", sessionID: "ses_a" };
  let model: unknown = { providerID: "stub", modelID: "one", variant: "careful" };
  const layers: (() => Layer)[] = [];
  const left = vi.fn();
  const context = {
    keymap: { layer: (made: () => Layer) => void layers.push(made), commands: () => listed },
    ui: ui ?? { model: { current: () => model } },
  };
  const stop = watchNewSession(context, { current: () => page }, left);
  const covered = () => layers.flatMap((made) => made().commands);
  return {
    left,
    layers,
    listed,
    covered,
    stop,
    run: (id: string) => covered().find((command) => command.id === id)?.run(),
    goHome: () => (page = { type: "home" }),
    pick: (next: unknown) => (model = next),
  };
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubEnv("KEEPDECK_BRIDGE", "{}");
  vi.stubEnv("OPENCODE_KEEPDECK_SCREEN_DIR", undefined);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

describe("the cover over /new and /clear", () => {
  it("carries the client's own entries, so the palette and the slash list lose nothing", () => {
    const { covered, layers, goHome } = setup();
    expect(covered()).toEqual(OWN.map((own) => ({ ...own, run: expect.any(Function) })));
    expect(layers.map((made) => made().mode)).toEqual(["global", "global"]);
    // As the client does: suggested only while a conversation is on screen.
    goHome();
    expect(covered().map(({ suggested }) => suggested)).toEqual([false, undefined]);
  });

  it("is laid once a command is listed, and only once", () => {
    const { covered, layers, listed } = setup({ listed: [OWN[0]] });
    expect(covered().map(({ id }) => id)).toEqual(["session.new"]);
    listed.push(OWN[1]);
    vi.advanceTimersByTime(3 * POLL_MS);
    expect(covered().map(({ id }) => id)).toEqual(["session.new", "session.clear"]);
    expect(layers).toHaveLength(2);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("is not laid for a command that never comes", () => {
    const { layers } = setup({ listed: [] });
    vi.advanceTimersByTime(60_000);
    expect(layers).toEqual([]);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("is never laid on Native, nor where the client is unknown", () => {
    vi.stubEnv("OPENCODE_KEEPDECK_SCREEN_DIR", "/screen");
    expect(setup().layers).toEqual([]);
    vi.stubEnv("OPENCODE_KEEPDECK_SCREEN_DIR", undefined);
    vi.stubEnv("KEEPDECK_BRIDGE", undefined);
    expect(setup().layers).toEqual([]);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("leaves a client without these parts of the keymap alone", () => {
    for (const keymap of [undefined, {}, { layer: () => {} }, { layer: () => {}, commands: () => { throw new Error("no"); } }]) {
      expect(() => watchNewSession({ keymap }, { current: () => null }, () => {})()).not.toThrow();
    }
  });
});

describe("a /new or /clear", () => {
  it.each(["session.new", "session.clear"])("by %s tells the pair left, and passes the command on", (id) => {
    const { run, left, goHome, pick } = setup();
    expect(run(id)).toBe(false);
    expect(left).toHaveBeenCalledOnce();
    const told = left.mock.calls[0][0];
    expect(told).toMatchObject({ sessionID: "ses_a", model: { providerID: "stub", id: "one", variant: "careful" } });
    // What the home screen's composer has, once it is there.
    goHome();
    expect(told.kept()).toBe(true);
    pick({ providerID: "stub", modelID: "one" });
    expect(told.kept()).toBe(false);
    pick(undefined);
    expect(told.kept()).toBe(false);
  });

  it("reads no variant and the default one as the same", () => {
    const { run, left, pick } = setup();
    pick({ providerID: "stub", modelID: "one", variant: "default" });
    run("session.new");
    expect(left.mock.calls[0][0].model).toEqual({ providerID: "stub", id: "one" });
    pick({ providerID: "stub", modelID: "one" });
    expect(left.mock.calls[0][0].kept()).toBe(true);
  });

  it("tells nothing on the home screen, without a model, or once stopped — and is passed on all the same", () => {
    const home = setup();
    home.goHome();
    expect(home.run("session.new")).toBe(false);
    const bare = setup();
    bare.pick(undefined);
    expect(bare.run("session.new")).toBe(false);
    const stopped = setup();
    stopped.stop();
    expect(stopped.run("session.new")).toBe(false);
    for (const { left } of [home, bare, stopped]) expect(left).not.toHaveBeenCalled();
  });

  it("is passed on whatever fails", () => {
    const { run, left } = setup({ ui: { model: { current: () => { throw new Error("not ready"); } } } });
    expect(run("session.new")).toBe(false);
    expect(left).not.toHaveBeenCalled();
    expect(setup({ ui: {} }).run("session.clear")).toBe(false);
    const failing = setup();
    failing.left.mockImplementation(() => { throw new Error("no"); });
    expect(failing.run("session.new")).toBe(false);
  });
});
