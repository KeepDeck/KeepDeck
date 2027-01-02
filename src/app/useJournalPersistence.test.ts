// @vitest-environment happy-dom
import { act, createElement, useEffect, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { decodeJournalLines, encodeJournalEvent } from "../domain/journal/persist";
import { foldJournal, type JournalEvent } from "../domain/journal";
import { createProjectInstance } from "../domain/projectInstance";
import { seatOnRoot } from "../domain/deck/teams/testSupport";
import type { Deck } from "./useDeck";
import { useDeck } from "./useDeck";
import { draftActions, type AllDeckActions } from "./deckActions";
import { createDeckStore } from "./deckStore";
import type {
  DeckPersistence,
  DeckPersistenceSnapshot,
} from "./deckPersistence";
import {
  createJournalPersistence,
  type JournalPersistence,
} from "./journalPersistence";
import type { ModelChoice } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";

const ipc = vi.hoisted(() => ({
  loadJournal: vi.fn<() => Promise<string[]>>(),
  appendJournal: vi.fn<(lines: string[]) => Promise<void>>(() => Promise.resolve()),
  compactJournal: vi.fn<(lines: string[]) => Promise<void>>(() => Promise.resolve()),
  pruneJournal: vi.fn<() => Promise<number>>(() => Promise.resolve(0)),
}));
vi.mock("../ipc/journal", () => ipc);

const T = "2026-07-18T10:00:00.000Z";

const storedLine = (projectId: string, sessionId: string, agent = "claude", cwd = "/repo"): string =>
  encodeJournalEvent({
    e: "bound",
    v: 1,
    projectId,
    record: {
      agent,
      sessionId,
      cwd,
      boundAt: T,
      paneId: "pane-1",
    },
  } satisfies JournalEvent);

let deck: Deck;
/** Every transition of the deck over the probe's store — those that move
 * a frame's key included, which the app writes through its two writers. */
let transitions: AllDeckActions;
let journalPersistence: JournalPersistence;

function mutablePersistence(initial: DeckPersistenceSnapshot): {
  port: DeckPersistence;
  set(next: DeckPersistenceSnapshot): void;
} {
  let snapshot = initial;
  const listeners = new Set<() => void>();
  return {
    port: {
      connected() {},
      getSnapshot: () => snapshot,
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      dispose() {},
    },
    set(next) {
      snapshot = next;
      for (const listener of [...listeners]) listener();
    },
  };
}

type ProbeProps = { restoring: boolean; frozen: boolean; waitingForHost?: boolean; savedProjects?: ReadonlySet<string> };

function Probe({ restoring, frozen, waitingForHost = false, savedProjects }: ProbeProps) {
  const [owners] = useState(() => {
    const store = createDeckStore();
    const persistence = mutablePersistence({
      restoring,
      waitingForHost,
      frozen: frozen ? { kind: "unreadable" } : null,
      load: frozen ? "readFailed" : null,
      savedProjects,
    });
    return {
      store,
      persistence,
      journal: createJournalPersistence(store, persistence.port),
    };
  });
  useEffect(() => {
    owners.persistence.set({
      restoring,
      waitingForHost,
      frozen: frozen ? { kind: "unreadable" } : null,
      load: frozen ? "readFailed" : restoring ? null : "loaded",
      savedProjects,
    });
  }, [frozen, owners, restoring, waitingForHost, savedProjects]);
  journalPersistence = owners.journal;
  deck = useDeck(owners.store);
  transitions = draftActions(owners.store);
  return null;
}

/** Project `id` with one agent on its root team. */
const oneAgent = (id: string) =>
  seatOnRoot({
    id,
    instance: createProjectInstance(),
    name: id,
    folders: [{ id: "root", path: "/repo" }],
    worktreeBaseDir: null,
    panes: [{ id: `${id}-pane-1`, agentType: "claude" }],
  });

const addProject = (id: string) => deck.createProject(oneAgent(id));

/** Hydrate the deck with one project, as a real boot restore would —
 * journal keys only attach to RESTORED project ids. */
const restoreProject = (id: string) =>
  deck.hydrate({
    projects: [oneAgent(id)],
    activeId: id,
    viewByProject: {},
    recentTeams: [],
    journal: { records: {}, tail: [] },
  });

describe("useJournalPersistence", () => {
  let root: Root;

  beforeEach(() => {
    ipc.loadJournal.mockReset();
    ipc.appendJournal.mockClear();
    ipc.appendJournal.mockImplementation(() => Promise.resolve());
    ipc.compactJournal.mockClear();
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });

  afterEach(() => {
    act(() => root.unmount());
    journalPersistence.dispose();
  });

  const mount = async (props: ProbeProps) => {
    await act(async () => root.render(createElement(Probe, props)));
    await act(async () => {});
  };

  it("hydrates after the deck restored and never writes an orphan's absence as a close", async () => {
    ipc.loadJournal.mockResolvedValue([
      storedLine("ws-1", "s-old"),
      storedLine("ws-ghost", "s-orphan"),
    ]);
    await mount({ restoring: true, frozen: false });
    act(() => {
      restoreProject("ws-1");
    });
    expect(deck.journal.records).toEqual({}); // not hydrated while restoring
    await mount({ restoring: false, frozen: false, waitingForHost: true });
    expect((await journalPersistence.read)?.records["ws-1"][0].state).toBe("live");
    expect(deck.journal.records).toEqual({});
    expect(ipc.appendJournal).not.toHaveBeenCalled();

    await mount({ restoring: false, frozen: false });

    expect(deck.journal.records["ws-1"]).toHaveLength(1);
    expect(deck.journal.records["ws-1"][0]).toMatchObject({
      sessionId: "s-old",
      state: "closed", // demoted: its process died with the previous run
    });
    expect("ws-ghost" in deck.journal.records).toBe(false);
    await act(async () => {});
    expect(deck.journal.tail).toEqual([]);
    const appended = ipc.appendJournal.mock.calls.flat(2).join("\n");
    expect(appended).not.toContain('"ws-ghost"');
    expect(appended).toContain('"sealed"');
  });

  it("appends a binding's event the moment it lands and trims the outbox", async () => {
    ipc.loadJournal.mockResolvedValue([]);
    await mount({ restoring: false, frozen: false });
    act(() => {
      addProject("ws-1");
    });
    ipc.appendJournal.mockClear();

    act(() =>
      deck.setPaneSession("ws-1", "ws-1-pane-1", { id: "s-new", boundAt: T }),
    );
    await act(async () => {});

    expect(ipc.appendJournal).toHaveBeenCalledTimes(1);
    expect(ipc.appendJournal.mock.calls[0][0][0]).toContain('"s-new"');
    expect(deck.journal.tail).toEqual([]);
    expect(deck.journal.records["ws-1"][0]).toMatchObject({
      sessionId: "s-new",
      state: "live",
    });
  });

  it("a failed append keeps the events queued for the next try", async () => {
    ipc.loadJournal.mockResolvedValue([]);
    await mount({ restoring: false, frozen: false });
    act(() => {
      addProject("ws-1");
    });
    ipc.appendJournal.mockRejectedValueOnce(new Error("disk full"));

    act(() =>
      deck.setPaneSession("ws-1", "ws-1-pane-1", { id: "s-new", boundAt: T }),
    );
    await act(async () => {});
    expect(deck.journal.tail).toHaveLength(1);

    // The next event retries the whole queue in order.
    act(() => transitions.closeAgent("ws-1", "ws-1-pane-1"));
    await act(async () => {});
    expect(deck.journal.tail).toEqual([]);
    const calls = ipc.appendJournal.mock.calls;
    expect(calls[calls.length - 1][0]).toHaveLength(2);
  });

  it.each([
    { partial: [], count: 1, garbage: undefined },
    { partial: ["{torn"], count: 2, garbage: 1 },
    { partial: [storedLine("ws-1", "an-unseen-session")], count: null, garbage: undefined },
  ])("recounts a successful retry against the index after a failed append ($count)", async ({ partial, count, garbage }) => {
    vi.useFakeTimers();
    try {
      const disk: string[] = [];
      ipc.loadJournal.mockImplementation(async () => [...disk]);
      await mount({ restoring: false, frozen: false });
      act(() => {
        addProject("ws-1");
      });
      ipc.appendJournal.mockImplementationOnce(async () => {
        disk.push(...partial);
        throw new Error("disk full");
      }).mockImplementation(async (lines) => { disk.push(...lines); });

      act(() =>
        deck.setPaneSession("ws-1", "ws-1-pane-1", { id: "s-new", boundAt: T }),
      );
      await act(async () => {});
      expect(deck.journal.tail).toHaveLength(1); // the flight failed
      expect(journalPersistence.current().journalLines).toBeNull();

      // NO further journal events happen — only the retry timer fires.
      await act(async () => {
        vi.advanceTimersByTime(2100);
      });
      await act(async () => {});
      expect(deck.journal.tail).toEqual([]);
      expect(journalPersistence.current().journalLines).toBe(count);
      expect(journalPersistence.current().incomplete?.garbage).toBe(garbage);
    } finally {
      vi.useRealTimers();
    }
  });

  it("frozen: never hydrates and never appends — the parked deck must not prune history", async () => {
    ipc.loadJournal.mockResolvedValue([storedLine("ws-1", "s-old")]);
    await mount({ restoring: false, frozen: true });

    expect(deck.journal.records).toEqual({});
    expect(ipc.appendJournal).not.toHaveBeenCalled();
    expect(ipc.compactJournal).not.toHaveBeenCalled();
  });

  it("says what the file held, whatever this run binds beside it", async () => {
    const foreign = JSON.stringify({ e: "moved", v: 1, projectId: "ws-1" });
    ipc.loadJournal.mockResolvedValue([storedLine("ws-ghost", "s-orphan"), "{torn", foreign]);
    await mount({ restoring: false, frozen: false });
    const read = await journalPersistence.read;
    expect(read?.foreign).toBe(true);
    // Hydrating has pruned it from the live journal by now.
    expect(read?.records["ws-ghost"]).toMatchObject([{ sessionId: "s-orphan", state: "live" }]);
  });

  it("says that the file could not be read, not that it was empty", async () => {
    ipc.loadJournal.mockRejectedValue(new Error("denied"));
    await mount({ restoring: false, frozen: false });
    expect(await journalPersistence.read).toBeNull();
  });

  describe("what a conversation last ran on", () => {
    const alpha = { id: "alpha", effort: "high" };
    const said = (choice: ModelChoice) =>
      JSON.stringify({ e: "ran", v: 1, projectId: "ws-1", sessionId: "s-old", choice, at: T });
    const stored = () => [storedLine("ws-1", "s-old"), said(alpha)];

    it("waits for the file, and is known before the deck has taken it", async () => {
      let give: (lines: string[]) => void = () => {};
      ipc.loadJournal.mockReturnValue(new Promise((resolve) => { give = resolve; }));
      await mount({ restoring: true, frozen: false });
      const answered = vi.fn();
      void journalPersistence.lastModel("claude", "s-old").then(answered);
      await act(async () => {});
      expect(answered).not.toHaveBeenCalled();
      await act(async () => give(stored()));
      expect(answered).toHaveBeenCalledExactlyOnceWith(alpha);
    });

    it("is not known when the file cannot be read, and nothing fails", async () => {
      ipc.loadJournal.mockRejectedValue(new Error("denied"));
      await mount({ restoring: false, frozen: false });
      expect(await journalPersistence.lastModel("claude", "s-old")).toBeUndefined();
    });
  });

  const history = [
    ...Array.from({ length: 600 }, () => storedLine("ws-1", "shared")),
    storedLine("ws-1", "shared", "codex", "/other"),
  ];

  const restoreHistory = async (lines: string[]) => {
    ipc.loadJournal.mockImplementation(async () => [...lines]);
    await mount({ restoring: true, frozen: false });
    act(() => restoreProject("ws-1"));
    await mount({ restoring: false, frozen: false, savedProjects: new Set(["ws-1"]) });
    return journalPersistence.read;
  };

  async function reload(lines: string[]) {
    ipc.loadJournal.mockResolvedValue([...lines, ...ipc.appendJournal.mock.calls.flat(2)]);
    const persistence = mutablePersistence({
      restoring: true, waitingForHost: false, frozen: null, load: null,
    });
    const next = createJournalPersistence(createDeckStore(), persistence.port);
    try {
      return await next.read;
    } finally {
      next.dispose();
    }
  }

  it("queues a recovered binding before a close can overtake boot compaction", async () => {
    const project = oneAgent("ws-1");
    const pane = project.panes[0];
    pane.session = { id: "shared", boundAt: T };
    pane.start = { kind: "fixed", cwd: "/old", branch: "original" };
    const store = createDeckStore();
    const actions = draftActions(store);
    actions.hydrate({ ...store.getSnapshot(), projects: [project], activeId: project.id });
    const persistence = mutablePersistence({ restoring: false, waitingForHost: false, frozen: null, load: "loaded", savedProjects: new Set([project.id]) });
    ipc.loadJournal.mockResolvedValue(Array.from({ length: 600 }, () => storedLine(project.id, "shared", "codex", "/other")));
    let finish = () => {};
    const compacted = new Promise<void>(resolve => (finish = resolve));
    ipc.compactJournal.mockReturnValueOnce(compacted);
    journalPersistence = createJournalPersistence(store, persistence.port, () => [
      { project: project.id, pane: pane.id, conversation: { agent: "claude", session: "shared" } },
    ]);
    await journalPersistence.read;
    actions.closeAgent(project.id, pane.id);
    expect(store.getSnapshot().journal.tail[0]).toMatchObject({
      e: "bound", record: { agent: "claude", sessionId: "shared", cwd: "/old", branch: "original", boundAt: T },
    });
    finish();
    await compacted;
    const replay = await reload(ipc.compactJournal.mock.calls[0][0]);
    expect(replay?.records[project.id]).toMatchObject([
      { agent: "codex", state: "closed", cwd: "/other" },
      { agent: "claude", state: "closed", cwd: "/old", branch: "original" },
    ]);
  });

  it("keeps both agents' paths and their own changes through compaction and reload", async () => {
    const key = { v: 1, projectId: "ws-1", sessionId: "shared", at: T } as const;
    await restoreHistory([
      ...history,
      encodeJournalEvent({ ...key, e: "ran", agent: "codex", choice: { id: "alpha" } }),
      encodeJournalEvent({ ...key, e: "sealed", agent: "claude", title: "before" }),
    ]);

    const [snapshot] = ipc.compactJournal.mock.calls[0];
    expect(snapshot).toHaveLength(2);
    const { records } = foldJournal(decodeJournalLines(snapshot).events);
    expect(records["ws-1"]).toMatchObject([
      { agent: "claude", cwd: "/repo", state: "closed", title: "before", endedAt: T },
      { agent: "codex", cwd: "/other", state: "live", ran: { choice: { id: "alpha" }, at: T } },
    ]);
    expect(records["ws-1"][0].ran).toBeUndefined();
    const replay = await reload(snapshot);
    expect(replay?.records).toEqual(deck.journal.records);
    expect(replay?.incomplete).toBeUndefined();
  });

  it.each([false, true])("recounts a failed boot compaction only if its source still agrees with the index (changed: %s)", async (changed) => {
    const lines = [...history];
    ipc.compactJournal.mockImplementationOnce(async () => {
      if (changed) lines[0] = storedLine("ws-1", "external");
      throw new Error("disk full");
    });
    await restoreHistory(lines);
    expect(journalPersistence.current().journalLines).toBe(changed ? null : lines.length + 2);
  });

  it.each([
    ["torn", "{torn"],
    ["foreign", '{"v":2,"e":"bound","projectId":"ws-1"}'],
    ["ambiguous", '{"v":1,"e":"deleted","projectId":"ws-1","sessionId":"shared","at":"2"}'],
  ])("retains evidence of incomplete history after reload (%s line)", async (_, line) => {
    const lines = [...history, line];
    const read = await restoreHistory(lines);
    expect(ipc.compactJournal).not.toHaveBeenCalled();
    expect(read?.incomplete).toBeDefined();
    expect(ipc.appendJournal).not.toHaveBeenCalled();
    const replay = await reload(lines);
    expect(replay?.incomplete).toEqual(read?.incomplete);
    expect(replay?.records["ws-1"].map((r) => r.cwd)).toEqual(["/repo", "/other"]);
  });
});
