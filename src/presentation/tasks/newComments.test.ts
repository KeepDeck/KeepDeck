import { describe, expect, it } from "vitest";
import { momentOf } from "./moment";
import { seenAfter, unseenBelow } from "./newComments";

const comment = (n: number, mine = false) => ({ key: `comment-${n}`, n, mine, who: "lead", at: momentOf(0, 0), body: "said" });
const thread = (count: number) => Array.from({ length: count }, (_, i) => comment(i + 1));

describe("unseenBelow", () => {
  it("counts what came after the greatest one seen, and names the first of it", () => {
    expect(unseenBelow(thread(6), 6)).toBeNull();
    expect(unseenBelow(thread(7), 6)).toEqual({ words: "1 new comment", row: "comment:comment-7" });
    expect(unseenBelow(thread(8), 6)).toEqual({ words: "2 new comments", row: "comment:comment-7" });
  });

  it("does not announce the person's own comment to them", () => {
    expect(unseenBelow([...thread(6), comment(7, true)], 6)).toBeNull();
    expect(unseenBelow([...thread(6), comment(7), comment(8, true), comment(9)], 6)).toEqual({ words: "2 new comments", row: "comment:comment-7" });
    expect(unseenBelow([...thread(6), comment(7, true), comment(8)], 6)).toEqual({ words: "1 new comment", row: "comment:comment-8" });
  });

  it("has no news before the first answer", () => {
    expect(unseenBelow(thread(6), null)).toBeNull();
  });
});

describe("seenAfter", () => {
  it("takes the whole first answer as seen, wherever the view stands", () => {
    expect(seenAfter(null, [], { detailsRead: false, atFoot: true })).toBeNull();
    expect(seenAfter(null, thread(6), { detailsRead: true, atFoot: false })).toBe(6);
    expect(seenAfter(null, [], { detailsRead: true, atFoot: false })).toBe(0);
  });

  it("then rises only at the foot", () => {
    expect(seenAfter(6, thread(8), { detailsRead: true, atFoot: false })).toBe(6);
    expect(seenAfter(6, thread(8), { detailsRead: true, atFoot: true })).toBe(8);
  });
});
