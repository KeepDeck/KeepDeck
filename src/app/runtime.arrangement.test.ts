import { createCommandRegistry } from "./commands/registry";
// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DownloadBackend } from "./downloadManager";
import type { FeedAnswer } from "../ipc/arrangement";
import type { Feed } from "../ipc/generated/arrangement/Feed";
import type { Claim } from "../ipc/terminal";

/** The doors the runtime's start crosses on its way to the arrangement: the
 * window's claim and the stored deck, each answered when the test says, and
 * the feed door, which numbers what it is fed. Every other door of the app
 * gives no answer — a call into Tauri that never comes back. */
const doors = vi.hoisted(() => {
  /** A promise and its resolve. */
  function pending<T>() {
    let resolve: (value: T) => void = () => {};
    const promise = new Promise<T>((settle) => {
      resolve = settle;
    });
    return { promise, resolve };
  }
  const fed: Feed[] = [];
  return {
    fed,
    claim: pending<Claim>(),
    deck: pending<string | null>(),
    reset() {
      fed.length = 0;
      this.claim = pending<Claim>();
      this.deck = pending<string | null>();
    },
  };
});

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
  invoke: () => new Promise(() => {}),
}));
vi.mock("@tauri-apps/api/event", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tauri-apps/api/event")>()),
  listen: () => new Promise(() => {}),
}));
vi.mock("../ipc/terminal", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../ipc/terminal")>()),
  claimTerminals: () => doors.claim.promise,
}));
vi.mock("../ipc/state", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../ipc/state")>()),
  loadDeckState: () => doors.deck.promise,
  quarantineDeckState: () => Promise.resolve(),
}));
vi.mock("./settingsManager", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./settingsManager")>()),
  initSettings: () => Promise.resolve(),
}));
vi.mock("../ipc/arrangement", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../ipc/arrangement")>()),
  arrangementFeed: (feed: Feed): Promise<FeedAnswer> => {
    doors.fed.push(feed);
    return Promise.resolve({ kind: "answered", fed: { kind: "numbered", n: doors.fed.length } });
  },
  arrangementSubscribe: () => Promise.resolve(),
}));

import { createAppRuntime } from "./runtime";

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

const CLAIMED: Claim = { kind: "claimed", marker: { width: 4, height: 1, period: 8 } };

function backend(): DownloadBackend {
  return {
    start: vi.fn(async () => new Promise<void>(() => {})),
    cancel: vi.fn(async () => {}),
    exists: vi.fn(async () => false),
    remove: vi.fn(async () => {}),
  };
}

/** The deck messages the arrangement was fed. */
const decksFed = () => doors.fed.filter((feed) => feed.kind === "deck");

describe("the runtime's start, for the arrangement", () => {
  let dispose: (() => void) | null = null;
  afterEach(() => {
    dispose?.();
    dispose = null;
    doors.reset();
  });

  function started() {
    const runtime = createAppRuntime({ kind: "pageActivated", page: 1, revision: 0 }, backend(), createCommandRegistry());
    dispose = () => runtime.dispose();
    runtime.start(document);
    return runtime;
  }

  it("tells the arrangement the deck's members only once the claim of the window's terminals is answered: the display told it the cell inside the claim", async () => {
    started();
    doors.deck.resolve(null);
    await flush();
    await flush();
    expect(decksFed(), "the deck loaded, the claim not answered").toEqual([]);

    doors.claim.resolve(CLAIMED);
    await flush();
    expect(decksFed()).toEqual([{ kind: "deck", loaded: "loaded", rosters: [] }]);
  });

  it("tells them only once the deck has loaded, and how", async () => {
    started();
    doors.claim.resolve(CLAIMED);
    await flush();
    expect(decksFed(), "the claim answered, the deck not loaded").toEqual([]);

    doors.deck.resolve("not json");
    await flush();
    await flush();
    expect(decksFed()).toEqual([{ kind: "deck", loaded: "quarantined", rosters: [] }]);
  });
});
