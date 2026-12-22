import { describe, expect, it } from "vitest";
import { cardRowEstimate, cardRowKey, cardRows, type CardRow } from "./cardRows";
import { momentOf } from "./moment";

const comment = (n: number, body = "said") => ({ key: `comment-${n}`, n, mine: false, who: "lead", at: momentOf(0, 0), body });
const change = (key: string) => ({ kind: "change" as const, key, who: "lead", text: "moved", at: momentOf(0, 0) });
const view = (open: boolean) => ({
  detailsRead: true,
  comments: [comment(1), comment(2)],
  commentsEmpty: null,
  changes: [change("a"), change("b")],
  changesEmpty: null,
  activity: { label: "Activity", open },
});

describe("cardRows — the open task as rows of one list", () => {
  it("reads the story, the comments under their heading, then the activity's toggle — its changes only while open", () => {
    expect(cardRows(view(false)).map(cardRowKey)).toEqual(["story", "comments", "comment:comment-1", "comment:comment-2", "activity"]);
    expect(cardRows(view(true)).map(cardRowKey)).toEqual([
      "story",
      "comments",
      "comment:comment-1",
      "comment:comment-2",
      "activity",
      "change:a",
      "change:b",
    ]);
  });

  it("is the story alone until the details are read — no heading over a thread nobody knows yet, the activity open or not", () => {
    for (const open of [false, true]) expect(cardRows({ ...view(open), detailsRead: false }).map(cardRowKey)).toEqual(["story"]);
  });

  it("keeps the heading and the toggle with no comments and no changes — they carry the word for none", () => {
    const empty = { detailsRead: true, comments: [], commentsEmpty: "Nothing said yet", changes: [], changesEmpty: "Nothing changed yet" };
    expect(cardRows({ ...empty, activity: { label: "Activity", open: true } })).toEqual([
      { kind: "story" },
      { kind: "comments", empty: "Nothing said yet" },
      { kind: "activity", empty: "Nothing changed yet" },
    ]);
    // Shut, the activity says nothing of what it holds.
    expect(cardRows({ ...empty, activity: { label: "Activity", open: false } })[2]).toEqual({ kind: "activity", empty: null });
  });

  it("keys a row by what it shows, never its place: a new comment leaves every other key as it was", () => {
    const before = cardRows(view(true)).map(cardRowKey);
    const after = cardRows({ ...view(true), comments: [comment(1), comment(2), comment(3)] }).map(cardRowKey);
    expect(after.filter((key) => key !== "comment:comment-3")).toEqual(before);
    // A comment and a change sharing a key are still two rows.
    expect(new Set([cardRowKey({ kind: "comment", comment: comment(7) }), cardRowKey({ kind: "change", change: change("comment-7") })]).size).toBe(2);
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
      { kind: "activity", empty: null },
      { kind: "change", change: change("a") },
    ];
    for (const row of kinds) expect(cardRowEstimate(row)).toBeGreaterThan(0);
  });
});
