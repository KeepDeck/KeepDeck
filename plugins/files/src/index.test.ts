import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  FileOpenHandler,
  FsEntry,
  OverlayContribution,
} from "@keepdeck/plugin-api";
import plugin, { OPEN_LINKS_KEY, registerFiles } from "./index";
import { fsOf, inertPorts } from "./filesPorts.test-support";
import {
  requestOpen,
  subscribeOpenRequests,
  takeOpenRequest,
} from "./openRequests";

/** A context fake covering exactly what activate() touches: registrations,
 * the settings value feed, fs.readDir for the scope probe. */
function makeCtx(values: Record<string, unknown> = {}) {
  const registered: FileOpenHandler[] = [];
  let onChange: ((values: Record<string, unknown>) => void) | undefined;
  const registerOverlay = vi.fn((_overlay: OverlayContribution) => ({
    dispose: vi.fn(),
  }));
  const readDir = vi.fn(async (_path: string): Promise<FsEntry[]> => []);
  const disposable = () => ({ dispose: vi.fn() });
  const ctx = inertPorts({
    ui: {
      registerView: vi.fn(disposable),
      registerOverlay,
      setOverlayCovers: vi.fn(),
    },
    openers: {
      register: vi.fn((handler: FileOpenHandler) => {
        registered.push(handler);
        return {
          dispose: () => {
            const at = registered.indexOf(handler);
            if (at >= 0) registered.splice(at, 1);
          },
        };
      }),
    },
    settings: {
      registerSection: vi.fn(disposable),
      read: vi.fn(async () => values),
      onChange: vi.fn((cb: (v: Record<string, unknown>) => void) => {
        onChange = cb;
        return { dispose: vi.fn() };
      }),
    },
    services: { fs: fsOf({ readDir }), opener: inertPorts().services.opener },
    log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
  });
  return {
    ctx,
    registered,
    registerOverlay,
    readDir,
    fireSettings: (v: Record<string, unknown>) => onChange?.(v),
  };
}

/** Consumer subscriptions made by tests, torn down between them. */
const cleanups: (() => void)[] = [];

afterEach(() => {
  for (const dispose of cleanups.splice(0)) dispose();
  takeOpenRequest(); // drain the open-request slot between tests
  void plugin.deactivate?.();
});

describe("Files plugin activation", () => {
  it("registers the peek opener by default — the toggle's default is on", async () => {
    const { ctx, registered } = makeCtx();
    await registerFiles(ctx);
    expect(registered.map((h) => h.id)).toEqual(["peek"]);
  });

  it("registers the viewer overlay UNCONDITIONALLY — the tree's own opens need it", async () => {
    const { ctx, registerOverlay } = makeCtx({ [OPEN_LINKS_KEY]: false });
    await registerFiles(ctx);
    expect(registerOverlay).toHaveBeenCalledTimes(1);
    expect(registerOverlay.mock.calls[0][0]).toMatchObject({ id: "viewer" });
  });

  it("derives the registration from the setting, both directions, live", async () => {
    const { ctx, registered, fireSettings } = makeCtx({
      [OPEN_LINKS_KEY]: false,
    });
    await registerFiles(ctx);
    expect(registered).toEqual([]); // stored off → never registered

    fireSettings({ [OPEN_LINKS_KEY]: true });
    expect(registered.map((h) => h.id)).toEqual(["peek"]);

    fireSettings({ [OPEN_LINKS_KEY]: false });
    expect(registered).toEqual([]); // toggle off → gone from the chain
  });
});

describe("the peek opener", () => {
  const entry = (name: string, kind: FsEntry["kind"]): FsEntry => ({
    name,
    path: `/repo/${name}`,
    kind,
    size: 1,
  });

  async function handler(
    readDirImpl: (path: string) => Promise<FsEntry[]>,
    opts: { consumer?: boolean } = {},
  ) {
    const made = makeCtx();
    made.readDir.mockImplementation(readDirImpl);
    await registerFiles(made.ctx);
    // The FilesOverlay stand-in: a handler only accepts while one listens.
    if (opts.consumer !== false) cleanups.push(subscribeOpenRequests(() => {}));
    return { open: made.registered[0].open, ...made };
  }

  it("opens an in-scope file: parks the request and accepts", async () => {
    const { open } = await handler(async () => [
      entry("readme.md", "file"),
    ]);
    expect(await open({ path: "/repo/readme.md" })).toBe(true);
    // The resident overlay consumes this; a terminal link must never
    // rearrange the user's layout.
    expect(takeOpenRequest()).toEqual({ path: "/repo/readme.md" });
  });

  it.each(["file", "missing", "error"])("consumes a late %s after a tree open without replacing it", async outcome => {
    let finish!: () => void;
    const { open } = await handler(async () => {
      await new Promise<void>(resolve => { finish = resolve; });
      if (outcome === "error") throw new Error();
      return outcome === "missing" ? [] : [entry("old.md", "file")];
    });
    const slow = open({ path: "/repo/old.md" });
    requestOpen({ path: "/repo/new.md" });
    expect(takeOpenRequest()).toEqual({ path: "/repo/new.md" });
    finish();
    expect(await slow).toBe(true);
    expect(takeOpenRequest()).toBeNull();
  });

  it("retires the earlier terminal click on another click or activation", async () => {
    let finish!: () => void;
    const { open } = await handler(async path => {
      if (path === "/repo") await new Promise<void>(resolve => { finish = resolve; });
      return [entry("file", "file")];
    });
    const first = open({ path: "/repo/file" });
    await open({ path: "/other/file" });
    finish();
    expect(await first).toBe(true);
    expect(takeOpenRequest()?.path).toBe("/other/file");
    const previous = open({ path: "/repo/file" });
    await plugin.deactivate?.();
    await registerFiles(makeCtx().ctx);
    finish();
    expect(await previous).toBe(true);
    expect(takeOpenRequest()).toBeNull();
  });

  it("does not open a preview or fall through after the original workspace goes away", async () => {
    let finish!: () => void;
    let live = true;
    const { ctx, open } = await handler(async () => {
      await new Promise<void>(resolve => { finish = resolve; });
      return [entry("old.md", "file")];
    });
    ctx.services.fs.previewScope = () => ({ current: () => live, subscribe: () => () => {} });
    const slow = open({ path: "/repo/old.md" });
    live = false;
    finish();
    expect(await slow).toBe(true);
    expect(takeOpenRequest()).toBeNull();
  });

  it("declines outside the fs scope — the probe's rejection is an answer", async () => {
    const { open } = await handler(async () => {
      throw new Error("outside the allowed roots");
    });
    expect(await open({ path: "/etc/hosts" })).toBe(false);
    expect(takeOpenRequest()).toBeNull();
  });

  it("declines a missing entry, a directory AND a symlink — the peek previews plain files", async () => {
    const { open } = await handler(async () => [
      entry("src", "dir"),
      entry("link", "symlink"),
    ]);
    expect(await open({ path: "/repo/gone.md" })).toBe(false);
    expect(await open({ path: "/repo/src" })).toBe(false);
    // A symlink may point at a directory or clean out of the fs scope (the
    // backend refuses to follow it there) — the system opener's job.
    expect(await open({ path: "/repo/link" })).toBe(false);
  });

  it("declines a rootless path without probing", async () => {
    const { open, readDir } = await handler(async () => []);
    readDir.mockClear();
    expect(await open({ path: "/" })).toBe(false);
    expect(readDir).not.toHaveBeenCalled();
  });

  it("declines when NO consumer is alive — an accepted click would land nowhere", async () => {
    // The plugin was disabled while the probe was in flight (the overlay is
    // gone), or the overlay crashed: "handled" would swallow the click.
    const { open } = await handler(async () => [entry("readme.md", "file")], {
      consumer: false,
    });
    expect(await open({ path: "/repo/readme.md" })).toBe(false);
    expect(takeOpenRequest()).toBeNull(); // nothing parked to replay later
  });

  it("deactivate drains a parked request — the next activation never replays a stale peek", async () => {
    requestOpen({ path: "/repo/old-click.md" });
    await plugin.deactivate?.();
    expect(takeOpenRequest()).toBeNull();
  });
});
