import { describe, expect, it } from "vitest";
import { cardRowEstimate, cardRowKey, cardRows, type CardRow } from "./cardRows";
import { momentOf } from "./moment";

const comment = (n: number, body = "said") => ({ key: `comment-${n}`, n, mine: false, who: "lead", at: momentOf(0, 0), body });
const change = (key: string) => ({ kind: "change" as const, key, who: "lead", text: "moved", at: momentOf(0, 0) });
const run = (...keys: string[]) => ({ kind: "run" as const, key: keys[0], who: "lead", text: `made ${keys.length} changes`, at: momentOf(0, 0), changes: keys.map(change) });
const NONE_OPEN: ReadonlySet<string> = new Set();
const view = (open: boolean) => ({
  detailsRead: true,
  comments: [comment(1), comment(2)],
  commentsEmpty: null,
  changes: [change("a"), change("b")],
  activity: { label: "Activity", open },
});

describe("cardRows — the open task as rows of one list", () => {
  it("reads the story, the comments under their heading, then the activity's toggle — its changes only while open", () => {
    expect(cardRows(view(false), NONE_OPEN).map(cardRowKey)).toEqual(["story", "comments", "comment:comment-1", "comment:comment-2", "activity"]);
    expect(cardRows(view(true), NONE_OPEN).map(cardRowKey)).toEqual([
      "story",
      "comments",
      "comment:comment-1",
      "comment:comment-2",
      "activity",
      "change:a",
      "change:b",
    ]);
  });

  it("holds a run's edits under its line once the person opened it, still open as it grows", () => {
    const keys = (openRuns: ReadonlySet<string>, ...edits: string[]) =>
      cardRows({ ...view(true), comments: [], changes: [change("made"), run(...edits), change("z")] }, openRuns)
        .slice(3)
        .map(cardRowKey);
    expect(keys(NONE_OPEN, "a", "b", "c")).toEqual(["change:made", "run:a", "change:z"]);
    const opened = new Set(["a"]);
    expect(keys(opened, "a", "b", "c")).toEqual(["change:made", "run:a", "change:a", "change:b", "change:c", "change:z"]);
    expect(keys(opened, "a", "b", "c", "d")).toEqual(["change:made", "run:a", "change:a", "change:b", "change:c", "change:d", "change:z"]);
  });

  it("is the story alone until the details are read — no heading over a thread nobody knows yet, the activity open or not", () => {
    for (const open of [false, true]) expect(cardRows({ ...view(open), detailsRead: false }, NONE_OPEN).map(cardRowKey)).toEqual(["story"]);
  });

  it("keeps the heading with no comments — it carries the word for none — and the toggle", () => {
    const empty = { detailsRead: true, comments: [], commentsEmpty: "Nothing said yet", changes: [] };
    expect(cardRows({ ...empty, activity: { label: "Activity", open: true } }, NONE_OPEN)).toEqual([
      { kind: "story" },
      { kind: "comments", empty: "Nothing said yet" },
      { kind: "activity" },
    ]);
  });

  it("keys a row by what it shows, never its place: a new comment leaves every other key as it was", () => {
    const before = cardRows(view(true), NONE_OPEN).map(cardRowKey);
    const after = cardRows({ ...view(true), comments: [comment(1), comment(2), comment(3)] }, NONE_OPEN).map(cardRowKey);
    expect(after.filter((key) => key !== "comment:comment-3")).toEqual(before);
    // A comment and a change sharing a key are still two rows.
    expect(new Set([cardRowKey({ kind: "comment", comment: comment(7) }), cardRowKey({ kind: "change", change: change("comment-7"), className: "" })]).size).toBe(2);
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
      { kind: "story" },
      { kind: "comments", empty: null },
      { kind: "activity" },
      { kind: "change", change: change("a"), className: "" },
      { kind: "run", run: run("a", "b", "c"), open: false },
    ];
    for (const row of kinds) expect(cardRowEstimate(row)).toBeGreaterThan(0);
  });
});
