import { expect, it } from "vitest";
import { answersTo, repliedTo, settledCalls, type TapeLine } from "./host";
import { followed } from "./tails";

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
  expect(settledCalls({ tape }, "wait")).toEqual([{ args: "first", error: "revoked" }, { args: "second", ok: "changed" }]);
});

it("only follows the file whose watch succeeded when the host answers out of order", () => {
  const tape: TapeLine[] = [
    { ms: 0, way: "page →", line: '{"id":1,"cmd":"usage_watch_session_file","args":{"paneId":"p","tail":{"path":"old"}}}' },
    { ms: 1, way: "page →", line: '{"id":2,"cmd":"usage_watch_session_file","args":{"paneId":"p","tail":{"path":"new"}}}' },
    { ms: 2, way: "← host", line: '{"id":2,"error":"spawn failed"}' },
  ];
  expect(followed({ tape }, "p")).toBe(false);
  tape.push({ ms: 3, way: "← host", line: '{"id":1,"ok":null}' });
  expect(followed({ tape }, "p", 0, "old")).toBe(true);
  expect(followed({ tape }, "p", 0, "new")).toBe(false);
  expect(followed({ tape }, "p", 1)).toBe(false);
});
