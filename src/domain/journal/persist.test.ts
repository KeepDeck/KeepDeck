import { describe, expect, it } from "vitest";
import {
  decodeJournalLines,
  encodeJournalEvent,
  shouldCompactJournal,
} from "./persist";
import {
  foldJournal,
  snapshotJournal,
  type JournalEvent,
  type JournalRecords,
} from "./sessionLog";

const T = "2026-07-19T12:00:00.000Z";

const EVENTS: JournalEvent[] = [
  {
    e: "bound",
    v: 2,
    projectId: "ws-1",
    record: {
      agent: "codex",
      sessionId: "s-1",
      cwd: "/repo",
      branch: "kd/x/1",
      team: "auth",
      teamId: "team-1",
      yolo: true,
      transcriptPath: "/t/s-1.jsonl",
      boundAt: T,
      paneId: "pane-1",
    },
  },
  { e: "sealed", v: 2, projectId: "ws-1", agent: "codex", sessionId: "s-1", title: "auth bug", at: T },
  { e: "ran", v: 2, projectId: "ws-1", agent: "codex", sessionId: "s-1", choice: { id: "alpha", effort: "high" }, at: T },
  { e: "deleted", v: 2, projectId: "ws-1", agent: "codex", sessionId: "s-1", at: T },
  { e: "projectDeleted", v: 2, projectId: "ws-1", at: T },
  { e: "projectClosing", v: 2, projectId: "ws-2", at: T },
  {
    e: "record",
    v: 2,
    projectId: "ws-2",
    record: {
      agent: "kimi",
      sessionId: "s-9",
      cwd: "/x",
      boundAt: T,
      state: "closed",
      endedAt: T,
    },
  },
];

describe("journal line codec", () => {
  it("round-trips every event kind", () => {
    const lines = EVENTS.map(encodeJournalEvent);
    const decoded = decodeJournalLines(lines);
    expect(decoded.events).toEqual(EVENTS);
    expect(decoded.garbage).toBe(0);
    expect(decoded.foreign).toBe(0);
  });

  it("counts torn/invalid lines as garbage and keeps folding the rest", () => {
    const lines = [
      encodeJournalEvent(EVENTS[0]),
      '{"e":"bound","v":2',
      '{"e":"sealed","v":2,"projectId":"ws-1"}',
      "[]",
      '{"e":"deleted","v":2,"projectId":"ws-1","agent":null,"sessionId":"s-1","at":"2"}',
    ];
    const decoded = decodeJournalLines(lines);
    expect(decoded.events).toEqual([EVENTS[0]]);
    expect(decoded.garbage).toBe(4);
    expect(decoded.foreign).toBe(0);
  });

  it("a malformed word of what it ran on costs that word, never the record", () => {
    const record = { agent: "claude", sessionId: "s", cwd: "/x", boundAt: T, state: "closed", endedAt: T };
    const line = (ran: unknown) => JSON.stringify({ e: "record", v: 2, projectId: "ws-1", record: { ...record, ran } });
    for (const ran of [undefined, null, "alpha", { choice: { id: "" }, at: T }, { choice: { id: "alpha" } }]) {
      expect(decodeJournalLines([line(ran)]).events).toStrictEqual([{ e: "record", v: 2, projectId: "ws-1", record }]);
    }
    const ran = { e: "ran", v: 2, projectId: "ws-1", sessionId: "s", choice: { id: "alpha" }, at: T };
    const bad = [{ ...ran, choice: { id: "alpha", effort: 7 } }, { ...ran, sessionId: undefined }, { ...ran, at: undefined }];
    expect(decodeJournalLines(bad.map((event) => JSON.stringify(event)))).toMatchObject({ events: [], garbage: 3, foreign: 0 });
  });

  it("classifies a newer build's lines as foreign, not garbage", () => {
    const decoded = decodeJournalLines([
      '{"e":"renamed","v":2,"projectId":"ws-1","at":"t"}',
      '{"e":"sealed","v":3,"projectId":"ws-1","sessionId":"s","at":"t","extra":1}',
    ]);
    expect(decoded.events).toEqual([]);
    expect(decoded.garbage).toBe(0);
    expect(decoded.foreign).toBe(2);
  });

  it("recognizes the transient before flag in an old snapshot without discarding unknown fields", () => {
    const stored = '{"e":"record","v":2,"projectId":"old","record":{"agent":"codex","sessionId":"s","cwd":"/repo","boundAt":"1","paneId":"p2","state":"live","ran":{"choice":{"id":"alpha"},"at":"2","before":true}}}';
    const decoded = decodeJournalLines([
      stored,
      stored.replace('"before":true', '"before":true,"unknown":1'),
      stored.replace('"before":true', '"before":false'),
    ]);
    expect(decoded.cleanupLines).toEqual([
      { kind: "history", project: "old" },
      { kind: "protected", project: "old" },
      { kind: "protected", project: "old" },
    ]);
    expect(decoded.events[0]).toMatchObject({ record: { ran: { choice: { id: "alpha" }, at: "2" } } });
    expect(decoded.events[0]).not.toHaveProperty("record.ran.before");
  });

  it("a compaction snapshot folds back to exactly the records it captured", () => {
    const records: JournalRecords = {
      "ws-1": [
        {
          agent: "claude",
          sessionId: "live-1",
          cwd: "/repo",
          team: "auth",
          boundAt: T,
          state: "live",
          paneId: "pane-1",
        },
        {
          agent: "opencode",
          sessionId: "done-1",
          cwd: "/repo",
          team: "auth",
          teamId: "team-1",
          title: "polish",
          boundAt: T,
          ran: { choice: { id: "alpha", effort: "high" }, at: T },
          state: "closed",
          endedAt: T,
        },
      ],
    };
    const lines = snapshotJournal(records).map(encodeJournalEvent);
    expect(foldJournal(decodeJournalLines(lines).events).records).toEqual(records);
  });
});

describe("shouldCompactJournal", () => {
  it("compacts only a long, mostly-superseded log", () => {
    expect(shouldCompactJournal(100, 1, false)).toBe(false); // short
    expect(shouldCompactJournal(600, 500, false)).toBe(false); // still contributing
    expect(shouldCompactJournal(900, 100, false)).toBe(true);
  });

  it("skips an incomplete journal", () => {
    expect(shouldCompactJournal(900, 100, true)).toBe(false);
  });
});
