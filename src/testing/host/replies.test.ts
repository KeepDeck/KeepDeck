import { expect, it } from "vitest";
import { answersTo, repliedTo, type TapeLine } from "./host";

it("counts a rejected request as settled without mistaking nested ids or events for replies", () => {
  const tape: TapeLine[] = [
    { ms: 0, way: "page →", line: '{"id":8,"cmd":"wait","args":"first"}' },
    { ms: 1, way: "page →", line: '{"id":9,"cmd":"wait","args":"second"}' },
    { ms: 2, way: "← host", line: '{"id":9,"event":"notice"}' },
    { ms: 3, way: "← host", line: '{"channel":5,"message":{"id":9,"ok":"changed"}}' },
    { ms: 4, way: "← host", line: '{"error":"revoked","id":8}' },
  ];
  expect(repliedTo({ tape }, "wait")).toEqual(["first"]);
  expect(answersTo({ tape }, "wait")).toEqual([]);
  tape.push({ ms: 5, way: "← host", line: '{"ok":"changed","id":9}' });
  expect(answersTo({ tape }, "wait")).toEqual(["changed"]);
});
