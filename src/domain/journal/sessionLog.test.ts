import type { ModelChoice } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import {
  applyJournalEvent,
  emptyJournal,
  flushJournalTail,
  foldJournal,
  hydrateJournalSlice,
  journalRows,
  lastRan,
  withJournalEvent,
  type JournalEvent,
  type JournalRecords,
} from "./sessionLog";

const T0 = "2026-07-19T10:00:00.000Z";
const T1 = "2026-07-19T11:00:00.000Z";
const T2 = "2026-07-19T12:00:00.000Z";

const bound = (
  projectId: string,
  sessionId: string,
  over: Partial<JournalEvent & { record: object }>["record"] = {},
): JournalEvent => ({
  e: "bound",
  v: 2,
  projectId,
  record: {
    agent: "claude",
    sessionId,
    cwd: "/repo",
    boundAt: T0,
    paneId: "pane-1",
    ...over,
  },
});

const ran = (projectId: string, sessionId: string, choice: ModelChoice, at: string): JournalEvent =>
  ({ e: "ran", agent: "claude", v: 2, projectId, sessionId, choice, at });

const HIGH: ModelChoice = { id: "alpha", effort: "high" };
const PLAIN: ModelChoice = { id: "plain" };

describe("the file read at once", () => {
  it("comes to what its events make one by one, in the same order", () => {
    const record = (sessionId: string) => ({ agent: "claude" as const, sessionId, cwd: "/r", boundAt: "1", paneId: "p-1" });
    const bound = (projectId: string, sessionId: string): JournalEvent => ({ e: "bound", v: 2, projectId, record: record(sessionId) });
    const gone = (projectId: string, sessionId: string): JournalEvent => ({ e: "deleted", agent: "claude", v: 2, projectId, sessionId, at: "2" });
    const events: JournalEvent[] = [
      bound("a", "1"), bound("b", "1"), bound("a", "2"), bound("c", "1"),
      { e: "bound", v: 2, projectId: "a", record: { ...record("1"), agent: "codex", cwd: "/other" } },
      { e: "ran", agent: "claude", v: 2, projectId: "a", sessionId: "2", choice: { id: "m" }, at: "2" },
      { e: "sealed", agent: "claude", v: 2, projectId: "a", sessionId: "2", at: "3", title: "t" },
      gone("a", "1"), bound("a", "1"), bound("a", "2"),
      gone("b", "1"), gone("b", "unknown"), bound("b", "2"),
      { e: "projectDeleted", v: 2, projectId: "c", at: "4" },
    ];
    const { records: file } = foldJournal(events);
    expect(JSON.stringify(file)).toBe(JSON.stringify(events.reduce(applyJournalEvent, {})));
    expect(file.a).toMatchObject([
      { agent: "claude", sessionId: "2", title: "t" },
      { agent: "codex", sessionId: "1", cwd: "/other" },
      { agent: "claude", sessionId: "1", cwd: "/r" },
    ]);
    expect(file.b).toMatchObject([{ sessionId: "2" }]);
  });
});

describe("what a conversation ran on", () => {
  const start = withJournalEvent(emptyJournal, bound("ws-1", "s-1"));

  it("is recorded once for any number of equal reports, and again when it changes", () => {
    let journal = withJournalEvent(start, ran("ws-1", "s-1", HIGH, T1));
    expect(journal.records["ws-1"][0].ran).toEqual({ choice: HIGH, at: T1 });
    const told = journal;
    for (let i = 0; i < 100; i += 1) journal = withJournalEvent(journal, ran("ws-1", "s-1", { ...HIGH }, T2));
    expect(journal).toBe(told);
    // A model without an effort leaves none of the old one.
    journal = withJournalEvent(journal, ran("ws-1", "s-1", PLAIN, T2));
    expect(journal.records["ws-1"][0].ran).toEqual({ choice: PLAIN, at: T2 });
    expect(journal.tail).toHaveLength(3);
  });

  it("outlives its close and a rebind", () => {
    let journal = withJournalEvent(start, ran("ws-1", "s-1", HIGH, T1));
    journal = withJournalEvent(journal, { e: "sealed", agent: "claude", v: 2, projectId: "ws-1", sessionId: "s-1", at: T1 });
    expect(journal.records["ws-1"][0]).toMatchObject({ state: "closed", ran: { choice: HIGH, at: T1 } });
    journal = withJournalEvent(journal, bound("ws-1", "s-1", { paneId: "pane-9" }));
    expect(journal.records["ws-1"][0]).toMatchObject({ state: "live", ran: { choice: HIGH, at: T1 } });
  });

  it("is told anew by the project a conversation comes back to, though it said the same there before", () => {
    const [low, T3] = [{ id: "alpha", effort: "low" }, "2026-07-19T13:00:00.000Z"];
    const { records: before } = foldJournal([bound("ws-1", "s-1"), ran("ws-1", "s-1", HIGH, T0), bound("ws-2", "s-1"), ran("ws-2", "s-1", low, T1)]);
    const back = bound("ws-1", "s-1", { paneId: "pane-9" });
    const both = new Set(["ws-1", "ws-2"]);
    for (const journal of [
      withJournalEvent({ records: before, tail: [] }, back),
      // Bound before the file was read.
      hydrateJournalSlice(withJournalEvent(emptyJournal, back), before, both, T2),
    ]) {
      expect(lastRan([journal.records], "claude", "s-1")).toEqual(low);
      const said = withJournalEvent(journal, ran("ws-1", "s-1", HIGH, T3));
      expect(lastRan([said.records], "claude", "s-1")).toEqual(HIGH);
      expect(withJournalEvent(said, ran("ws-1", "s-1", HIGH, T3))).toBe(said);
      // The file says so too.
      const file = said.tail.reduce(applyJournalEvent, before);
      expect(lastRan([file], "claude", "s-1")).toEqual(HIGH);
    }
  });

  it("is looked up over every project and journal, the newest word first", () => {
    const { records: here } = foldJournal([bound("ws-1", "s-1"), ran("ws-1", "s-1", PLAIN, T1), bound("ws-2", "s-1"), ran("ws-2", "s-1", HIGH, T2)]);
    const { records: stored } = foldJournal([bound("ws-1", "s-2"), ran("ws-1", "s-2", PLAIN, T0), bound("ws-1", "s-3")]);
    expect(lastRan([here, stored], "claude", "s-1")).toEqual(HIGH);
    expect(lastRan([here, stored], "claude", "s-2")).toEqual(PLAIN);
    expect(lastRan([here, stored], "claude", "s-3")).toBeUndefined();
    expect(lastRan([here, stored], "codex", "s-1")).toBeUndefined();
  });
});

describe("applyJournalEvent", () => {
  it("bound appends a live record; a re-bind upserts, keeping the frozen title", () => {
    let records: JournalRecords = {};
    records = applyJournalEvent(records, bound("ws-1", "s-1"));
    expect(records["ws-1"]).toHaveLength(1);
    expect(records["ws-1"][0]).toMatchObject({ state: "live", paneId: "pane-1" });

    records = applyJournalEvent(records, {
      e: "sealed",
      agent: "claude",
      v: 2,
      projectId: "ws-1",
      sessionId: "s-1",
      title: "fix the tests",
      at: T1,
    });
    records = applyJournalEvent(
      records,
      bound("ws-1", "s-1", { paneId: "pane-9", boundAt: T2 }),
    );
    expect(records["ws-1"]).toHaveLength(1);
    expect(records["ws-1"][0]).toMatchObject({
      state: "live",
      paneId: "pane-9",
      title: "fix the tests",
      boundAt: T2,
    });
  });

  it("sealed closes with endedAt and freezes the title; unknown session no-ops", () => {
    const start = applyJournalEvent({}, bound("ws-1", "s-1"));
    const sealed = applyJournalEvent(start, {
      e: "sealed",
      agent: "claude",
      v: 2,
      projectId: "ws-1",
      sessionId: "s-1",
      title: "refactor",
      at: T1,
    });
    expect(sealed["ws-1"][0]).toMatchObject({
      state: "closed",
      endedAt: T1,
      title: "refactor",
    });
    expect(
      applyJournalEvent(sealed, {
        e: "sealed",
        agent: "claude",
        v: 2,
        projectId: "ws-1",
        sessionId: "nope",
        at: T2,
      }),
    ).toBe(sealed);
  });

  it("deleted removes the record and drops an emptied project key", () => {
    let records = applyJournalEvent({}, bound("ws-1", "s-1"));
    records = applyJournalEvent(records, bound("ws-1", "s-2", { paneId: "pane-2" }));
    const one = applyJournalEvent(records, {
      e: "deleted",
      agent: "claude",
      v: 2,
      projectId: "ws-1",
      sessionId: "s-1",
      at: T1,
    });
    expect(one["ws-1"].map((r) => r.sessionId)).toEqual(["s-2"]);
    const none = applyJournalEvent(one, {
      e: "deleted",
      agent: "claude",
      v: 2,
      projectId: "ws-1",
      sessionId: "s-2",
      at: T1,
    });
    expect("ws-1" in none).toBe(false);
  });

  it("projectDeleted drops the whole key; absent key no-ops with the same ref", () => {
    const records = applyJournalEvent({}, bound("ws-1", "s-1"));
    const gone = applyJournalEvent(records, {
      e: "projectDeleted",
      v: 2,
      projectId: "ws-1",
      at: T1,
    });
    expect(gone).toEqual({});
    expect(
      applyJournalEvent(gone, { e: "projectDeleted", v: 2, projectId: "ws-1", at: T2 }),
    ).toBe(gone);
  });
});

describe("withJournalEvent", () => {
  it("queues the event only when it changed the records", () => {
    const one = withJournalEvent(emptyJournal, bound("ws-1", "s-1"));
    expect(one.tail).toHaveLength(1);
    const noop = withJournalEvent(one, {
      e: "deleted",
      agent: "claude",
      v: 2,
      projectId: "ws-1",
      sessionId: "ghost",
      at: T1,
    });
    expect(noop).toBe(one);
  });

  it("queues nothing for a bind that repeats one already recorded", () => {
    // The agents' SessionStart hooks fire again on every resume, /clear and
    // compaction. An identical re-report must cost nothing — otherwise each
    // one appends a line to journal.jsonl, fsyncs it, and re-renders the deck.
    // What makes them identical is the binding keeping its ORIGINAL stamp;
    // this is the half that turns that into no work.
    const one = withJournalEvent(emptyJournal, bound("ws-1", "s-1"));
    const again = withJournalEvent(one, bound("ws-1", "s-1"));

    expect(again).toBe(one);
    expect(again.tail).toHaveLength(1);
  });

  it("DOES queue a re-bind that carries something new", () => {
    // The counterpart: a record that genuinely differs — here a session
    // demoted to `closed` at boot and re-bound live by a resumed pane — has
    // to reach disk, which is the whole reason the same-id rebind stopped
    // being skipped.
    const old = bound("ws-1", "s-1", { team: "auth" });
    const closed = applyJournalEvent({}, old);
    const sealed = withJournalEvent(
      { records: closed, tail: [] },
      { e: "sealed", agent: "claude", v: 2, projectId: "ws-1", sessionId: "s-1", at: T1 },
    );
    const relive = withJournalEvent(sealed, old);

    expect(relive).not.toBe(sealed);
    expect(relive.records["ws-1"][0].state).toBe("live");

    // Only the team ID changes. A later old-format binding must also clear it.
    const identified = bound("ws-1", "s-1", { team: "auth", teamId: "team-1" });
    const journal = withJournalEvent(relive, identified);
    expect(journal.tail).toEqual([...relive.tail, identified]);
    expect(journal.records["ws-1"][0].teamId).toBe("team-1");
    expect(withJournalEvent(journal, old).records["ws-1"][0]).not.toHaveProperty("teamId");
  });
});

describe("foldJournal / flushJournalTail", () => {
  it("folds an event sequence into records", () => {
    const { records } = foldJournal([
      bound("ws-1", "s-1"),
      { e: "sealed", v: 2, projectId: "ws-1", sessionId: "s-1", at: T1 },
      bound("ws-2", "s-9", { paneId: "pane-3" }),
      { e: "projectDeleted", v: 2, projectId: "ws-2", at: T2 },
    ]);
    expect(Object.keys(records)).toEqual(["ws-1"]);
    expect(records["ws-1"][0]).toMatchObject({ state: "closed", endedAt: T1 });
  });

  it("a journal containing a 'deleted' event folds WITHOUT the forgotten row — the load path keeps reading what the app no longer writes", () => {
    // The "forget" button is gone, but "deleted" events already in real
    // journals must keep folding on load: dropping the fold branch would
    // resurrect every row the user ever forgot. This is the guard at the
    // DISPLAY level — journalRows is what the browser lists.
    const { records } = foldJournal([
      bound("ws-1", "s-1"),
      bound("ws-1", "s-2", { paneId: "pane-2" }),
      { e: "deleted", v: 2, projectId: "ws-1", sessionId: "s-1", at: T1 },
    ]);
    expect(journalRows(records, "ws-1").map((r) => r.sessionId)).toEqual(["s-2"]);
  });

  it("flush trims exactly the appended prefix; zero is a no-op ref", () => {
    let journal = withJournalEvent(emptyJournal, bound("ws-1", "s-1"));
    journal = withJournalEvent(journal, bound("ws-1", "s-2", { paneId: "p2" }));
    expect(flushJournalTail(journal, 0)).toBe(journal);
    const flushed = flushJournalTail(journal, 1);
    expect(flushed.tail).toHaveLength(1);
    expect(flushed.tail[0]).toMatchObject({ e: "bound" });
    expect(flushed.records).toBe(journal.records);
  });
});

describe("hydrateJournalSlice", () => {
  it("gives a record bound before the file was read what the file says it ran on, unless it knows better", () => {
    const { records: loaded } = foldJournal([bound("ws-1", "s-1"), ran("ws-1", "s-1", HIGH, T0)]);
    const early = withJournalEvent(emptyJournal, bound("ws-1", "s-1", { paneId: "pane-7" }));
    const live = new Set(["ws-1"]);
    const other = withJournalEvent(emptyJournal, bound("ws-1", "s-1", { agent: "codex", cwd: "/other" }));
    const hydrated = hydrateJournalSlice(other, loaded, live, T1);
    expect(hydrated.records["ws-1"]).toMatchObject([
      { agent: "claude", cwd: "/repo", state: "closed" },
      { agent: "codex", cwd: "/other", state: "live" },
    ]);
    expect(hydrated.records["ws-1"][1].ran).toBeUndefined();
    expect(hydrateJournalSlice(early, loaded, live, T1).records["ws-1"]).toMatchObject([
      { paneId: "pane-7", ran: { choice: HIGH, at: T0 } },
    ]);
    const spoke = withJournalEvent(early, ran("ws-1", "s-1", PLAIN, T1));
    expect(hydrateJournalSlice(spoke, loaded, live, T1).records["ws-1"]).toMatchObject([
      { paneId: "pane-7", ran: { choice: PLAIN, at: T1 } },
    ]);
  });

  it("prunes orphan projects, demotes live records, and lets this run's records win", () => {
    const loaded: JournalRecords = {
      "ws-1": [
        {
          agent: "claude",
          sessionId: "old",
          cwd: "/repo",
          boundAt: T0,
          state: "live",
          paneId: "pane-1",
        },
        {
          agent: "codex",
          sessionId: "done",
          cwd: "/repo",
          boundAt: T0,
          state: "closed",
          endedAt: T0,
        },
      ],
      "ws-gone": [
        {
          agent: "kimi",
          sessionId: "orphan",
          cwd: "/x",
          boundAt: T0,
          state: "closed",
          endedAt: T0,
        },
      ],
    };
    // A binding landed in this run before the load resolved.
    const current = withJournalEvent(
      emptyJournal,
      bound("ws-1", "old", { paneId: "pane-7", boundAt: T2 }),
    );

    const slice = hydrateJournalSlice(current, loaded, new Set(["ws-1"]), T1);

    expect("ws-gone" in slice.records).toBe(false);
    expect(slice.records["ws-1"].map((r) => r.sessionId).sort()).toEqual([
      "done",
      "old",
    ]);
    // The live loaded record demoted, then this run's binding overlaid it.
    const old = slice.records["ws-1"].find((r) => r.sessionId === "old");
    expect(old).toMatchObject({ state: "live", paneId: "pane-7", boundAt: T2 });
    // Only the demotion and the new binding reach disk; an absent project
    // alone does not establish that its history was closed.
    expect(slice.tail.reduce(applyJournalEvent, { "ws-1": loaded["ws-1"] })).toEqual(slice.records);
    expect(slice.tail.map((e) => e.e).sort()).toEqual([
      "bound",
      "sealed",
    ]);
  });
});

describe("journalRows", () => {
  it("orders newest binding first", () => {
    const { records } = foldJournal([
      bound("ws-1", "a", { boundAt: T0 }),
      bound("ws-1", "b", { boundAt: T2, paneId: "p2" }),
      bound("ws-1", "c", { boundAt: T1, paneId: "p3" }),
    ]);
    expect(journalRows(records, "ws-1").map((r) => r.sessionId)).toEqual([
      "b",
      "c",
      "a",
    ]);
    expect(journalRows(records, "absent")).toEqual([]);
  });
});
