import { describe, expect, it } from "vitest";
import { SESSIONS_ROW_KEY, cardRowEstimate, cardRowKey, cardRows, shownRowKey, type CardRow } from "./cardRows";
import { NOTHING_CHOSEN, linkRowKey, type LinkRowView, type LinksLineView } from "./linksView";
import { momentOf } from "./moment";

const comment = (n: number, body = "said") => ({ n, name: `comment ${n}`, mine: false, who: "lead", at: momentOf(0, 0), body });
const change = (key: string) => ({ kind: "change" as const, key, who: "lead", text: "moved", at: momentOf(0, 0), brief: null });
const run = (...keys: string[]) => ({ kind: "run" as const, key: keys[0], who: "lead", text: `made ${keys.length} changes`, at: momentOf(0, 0), changes: keys.map(change) });
const NONE_OPEN: ReadonlySet<string> = new Set();
const LINE: LinksLineView = { closable: null, held: null, tabs: [], ready: "Can start now", add: { label: "Add", opens: { kind: "link", as: "subtask" } } };
const FOLD: LinkRowView = { kind: "fold", key: "links:waits:closed", className: "", words: "2 closed", open: false, press: NOTHING_CHOSEN };
const NO_LINKS = { line: LINE, rows: [] };
const view = (open: boolean) => ({
  links: NO_LINKS,
  detailsRead: true,
  comments: [comment(1), comment(2)],
  commentsEmpty: null,
  changes: [change("a"), change("b")],
  activity: { label: "Activity", open },
});

describe("cardRows — the open task as rows of one list", () => {
  it("puts the sessions it is named in between the comments and the activity", () => {
    const sessions = { heading: "Sessions 5", folds: true, folded: true, rows: [] };
    const rows = cardRows(view(false), NONE_OPEN, sessions);
    expect(rows.map(cardRowKey)).toEqual(["keys", "links", "story", "comments", "comment:1", "comment:2", SESSIONS_ROW_KEY, "activity"]);
    expect(rows[6]).toEqual({ kind: "sessions", view: sessions });
    expect(cardRows({ ...view(false), detailsRead: false }, NONE_OPEN, sessions).map(cardRowKey)).toEqual(["keys", "links", "story"]);
  });

  it("reads the story, the comments under their heading, then the activity's toggle — its changes only while open", () => {
    expect(cardRows(view(false), NONE_OPEN, null).map(cardRowKey)).toEqual(["keys", "links", "story", "comments", "comment:1", "comment:2", "activity"]);
    expect(cardRows(view(true), NONE_OPEN, null).map(cardRowKey)).toEqual([
      "keys",
      "links",
      "story",
      "comments",
      "comment:1",
      "comment:2",
      "activity",
      "change:a",
      "change:b",
    ]);
  });

  it("holds a run's edits under its line once the person opened it, still open as it grows", () => {
    const keys = (openLines: ReadonlySet<string>, ...edits: string[]) =>
      cardRows({ ...view(true), comments: [], changes: [change("made"), run(...edits), change("z")] }, openLines, null)
        .slice(5)
        .map(cardRowKey);
    expect(keys(NONE_OPEN, "a", "b", "c")).toEqual(["change:made", "run:a", "change:z"]);
    const opened = new Set(["run:a"]);
    expect(keys(opened, "a", "b", "c")).toEqual(["change:made", "run:a", "change:a", "change:b", "change:c", "change:z"]);
    expect(keys(opened, "a", "b", "c", "d")).toEqual(["change:made", "run:a", "change:a", "change:b", "change:c", "change:d", "change:z"]);
  });

  it("holds a brief's earlier version under its opened line — one inside a run stays open as the run grows, and goes with it", () => {
    const edit = (key: string) => ({ ...change(key), brief: { v: 1, was: "Old.", now: "New." } });
    const keys = (openLines: ReadonlySet<string>, changes: Parameters<typeof cardRows>[0]["changes"]) =>
      cardRows({ ...view(true), comments: [], changes }, openLines, null)
        .slice(5)
        .map(cardRowKey);
    // The run and its first edit go by one key: opening one leaves the other.
    const grown = (...more: string[]) => [{ ...run("a", "b", "c", ...more), changes: [edit("a"), ...["b", "c", ...more].map(change)] }];
    expect(keys(new Set(["run:a"]), grown())).toEqual(["run:a", "change:a", "change:b", "change:c"]);
    expect(keys(new Set(["change:a"]), grown())).toEqual(["run:a"]);
    expect(keys(new Set(["run:a", "change:a"]), grown("d"))).toEqual(["run:a", "change:a", "brief:a", "change:b", "change:c", "change:d"]);
    // Its two faces are one row: the changes first, the version whole once asked.
    const faces = [["change:a"], ["change:a", "brief:a"]].map((open) => {
      const row = cardRows({ ...view(true), comments: [], changes: [edit("a")] }, new Set(open), null).find((one) => one.kind === "brief");
      return row?.kind === "brief" && row.whole;
    });
    expect(faces).toEqual([false, true]);
    // A change with nothing to open stays one row.
    expect(keys(new Set(["change:a"]), [change("a")])).toEqual(["change:a"]);
  });

  it("reads the links over the story, each line a row of its own, before the details are read too", () => {
    const links = { line: LINE, rows: [FOLD] };
    expect(cardRows({ ...view(false), links, detailsRead: false }, NONE_OPEN, null)).toEqual([{ kind: "keys" }, { kind: "links", line: LINE }, { kind: "link", link: FOLD }, { kind: "story" }]);
    expect(cardRows({ ...view(false), links }, NONE_OPEN, null).map(cardRowKey).slice(0, 5)).toEqual(["keys", "links", "links:waits:closed", "story", "comments"]);
  });

  it("ends at the story until the details are read — no heading over a thread nobody knows yet, the activity open or not", () => {
    for (const open of [false, true]) expect(cardRows({ ...view(open), detailsRead: false }, NONE_OPEN, null).map(cardRowKey)).toEqual(["keys", "links", "story"]);
  });

  it("keeps the heading with no comments — it carries the word for none — and the toggle", () => {
    const empty = { links: NO_LINKS, detailsRead: true, comments: [], commentsEmpty: "Nothing said yet", changes: [] };
    expect(cardRows({ ...empty, activity: { label: "Activity", open: true } }, NONE_OPEN, null)).toEqual([
      { kind: "keys" },
      { kind: "links", line: LINE },
      { kind: "story" },
      { kind: "comments", empty: "Nothing said yet" },
      { kind: "activity" },
    ]);
  });

  it("names the row of what a card is opened to show: the links at once, the brief and a comment once the details are read", () => {
    const rowsOf = (read: boolean) => cardRows({ ...view(true), detailsRead: read }, new Set(), null);
    // That it waits with its parent is said over its links, there before its details are.
    expect(shownRowKey({ kind: "hold" }, rowsOf(false), false)).toBe("links");
    const rowOf = (read: boolean) => [shownRowKey({ kind: "links", of: "waits" }, rowsOf(read), read), shownRowKey({ kind: "brief" }, rowsOf(read), read), shownRowKey({ kind: "comment", n: 2 }, rowsOf(read), read)];
    expect(rowOf(false)).toEqual(["links", null, null]);
    const keys = rowsOf(true).map(cardRowKey);
    for (const key of rowOf(true)) expect(keys).toContain(key);
  });

  it("waits for the row of a task just linked until the board tells of it", () => {
    const show = { kind: "links", of: "waits", id: "task-2" } as const;
    const row: LinkRowView = { ...FOLD, key: linkRowKey("waits", "task-2") };
    const rowsOf = (rows: LinkRowView[]) => cardRows({ ...view(true), links: { line: LINE, rows } }, new Set(), null);
    expect([shownRowKey(show, rowsOf([FOLD]), true), shownRowKey(show, rowsOf([FOLD, row]), false)]).toEqual([null, "links:waits:task-2"]);
  });

  it("keys a row by what it shows, never its place: a new comment leaves every other key as it was", () => {
    const before = cardRows(view(true), NONE_OPEN, null).map(cardRowKey);
    const after = cardRows({ ...view(true), comments: [comment(1), comment(2), comment(3)] }, NONE_OPEN, null).map(cardRowKey);
    expect(after.filter((key) => key !== "comment:3")).toEqual(before);
    // A comment and a change sharing a key are still two rows.
    expect(new Set([cardRowKey({ kind: "comment", comment: comment(7) }), cardRowKey({ kind: "change", change: change("7"), open: false, className: "" })]).size).toBe(2);
  });

  it("guesses a comment's height by its lines, so a long one is not placed as a short one", () => {
    const short = cardRowEstimate({ kind: "comment", comment: comment(1, "ok") });
    const long = cardRowEstimate({ kind: "comment", comment: comment(1, "x".repeat(560)) });
    const paragraphs = cardRowEstimate({ kind: "comment", comment: comment(1, "a\nb\nc") });
    expect(long).toBeGreaterThan(short * 3);
    expect(paragraphs).toBeGreaterThan(short);
    // A blank line between paragraphs takes a line's room too.
    expect(cardRowEstimate({ kind: "comment", comment: comment(1, "a\n\n\nb") })).toBeGreaterThan(
      cardRowEstimate({ kind: "comment", comment: comment(1, "a\nb") }),
    );
    // A line one character past full wraps: it takes two lines' room.
    const full = cardRowEstimate({ kind: "comment", comment: comment(1, "x".repeat(56)) });
    const past = cardRowEstimate({ kind: "comment", comment: comment(1, "x".repeat(57)) });
    expect(past).toBeGreaterThan(full);
    const kinds: CardRow[] = [
      { kind: "keys" },
      { kind: "links", line: LINE },
      { kind: "link", link: FOLD },
      { kind: "story" },
      { kind: "comments", empty: null },
      { kind: "activity" },
      { kind: "change", change: change("a"), open: false, className: "" },
      { kind: "run", run: run("a", "b", "c"), open: false },
      { kind: "brief", key: "a", brief: { v: 1, was: "", now: "x" }, whole: false, className: "" },
    ];
    for (const row of kinds) expect(cardRowEstimate(row)).toBeGreaterThan(0);
  });
});
