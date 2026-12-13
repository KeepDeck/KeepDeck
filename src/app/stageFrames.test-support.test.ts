import { describe, expect, it } from "vitest";
import type { FrameAnswer } from "../ipc/arrangement";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import { frameDoor, shownFrame } from "./stageFrames.test-support";

const ask = (team: string, members: string[], hidden: string[] = [], maximized: string | null = null): FrameAsk => ({
  team,
  members,
  view: { hidden, maximized },
});

const ONE = ask("team-1", ["pane-1", "pane-2"]);
const TWO = ask("team-2", ["pane-3"]);
const THREE = ask("team-3", ["pane-4", "pane-5", "pane-6"], ["pane-5"]);

/** Past every microtask: whatever was going to settle has. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** What `answer` settled to by now — `undefined` while it is held. Never
 * awaits the answer itself, so a door that holds for good fails the test
 * rather than hanging it. */
async function settled(answer: Promise<FrameAnswer>): Promise<FrameAnswer | undefined> {
  let value: FrameAnswer | undefined;
  void answer.then((given) => {
    value = given;
  });
  await flush();
  return value;
}

const framed = (rev: number, ...asks: FrameAsk[]): FrameAnswer => ({ kind: "framed", framed: { rev, frames: asks.map(shownFrame) } });

describe("frameDoor", () => {
  it("answers each call with a frame per ask, in the order asked, at the rev it is set to", async () => {
    const frames = frameDoor();
    frames.rev = 7;
    expect(await settled(frames.door([ONE, TWO]))).toEqual(framed(7, ONE, TWO));
    frames.rev = 8;
    expect(await settled(frames.door([THREE]))).toEqual(framed(8, THREE));
    expect(frames.calls).toEqual([[ONE, TWO], [THREE]]);
  });

  it("holds its answers until released, then gives them in the order asked", async () => {
    const frames = frameDoor();
    frames.hold();
    const given: string[] = [];
    const heard = (name: string) => (answer: FrameAnswer) => {
      given.push(name);
      return answer;
    };
    const first = frames.door([ONE]).then(heard("first"));
    frames.rev = 2;
    const second = frames.door([TWO]).then(heard("second"));
    await flush();
    expect(given).toEqual([]);

    frames.release();
    expect(await settled(first)).toEqual(framed(1, ONE));
    expect(await settled(second)).toEqual(framed(2, TWO));
    expect(given).toEqual(["first", "second"]);
    // Released, it holds no more.
    expect(await settled(frames.door([THREE]))).toEqual(framed(2, THREE));
  });

  it("answers the next call with the fault it is told to, and only that one", async () => {
    const frames = frameDoor();
    frames.fail({ kind: "refused", why: { kind: "noChrome" } });
    expect(await settled(frames.door([ONE]))).toEqual({ kind: "fault", fault: { kind: "refused", why: { kind: "noChrome" } } });
    expect(await settled(frames.door([ONE]))).toEqual(framed(1, ONE));
    frames.fail({ kind: "unreachable" });
    expect(await settled(frames.door([TWO]))).toEqual({ kind: "fault", fault: { kind: "unreachable" } });
    expect(await settled(frames.door([TWO]))).toEqual(framed(1, TWO));
  });
});

describe("shownFrame", () => {
  it("tiles every member, in the deck's order, each edge on the box's own lines", () => {
    const box = [
      { of: 0, px: 0 },
      { of: 1, px: 0 },
    ];
    const edges = { left: { line: 0, px: 0 }, right: { line: 1, px: 0 }, top: { line: 0, px: 0 }, bottom: { line: 1, px: 0 } };
    expect(shownFrame(ONE)).toEqual({
      across: box,
      down: box,
      tiles: [
        { pane: "pane-1", ...edges },
        { pane: "pane-2", ...edges },
      ],
    });
  });

  it("tiles the maximized member alone — hidden or not", () => {
    const panes = (asked: FrameAsk) => shownFrame(asked).tiles.map((tile) => tile.pane);
    expect(panes(ask("team-1", ["pane-1", "pane-2", "pane-3"], [], "pane-2"))).toEqual(["pane-2"]);
    expect(panes(ask("team-1", ["pane-1", "pane-2", "pane-3"], ["pane-2"], "pane-2"))).toEqual(["pane-2"]);
  });

  it("gives a hidden member no tile", () => {
    expect(shownFrame(THREE).tiles.map((tile) => tile.pane)).toEqual(["pane-4", "pane-6"]);
    expect(shownFrame(ask("team-1", ["pane-1", "pane-2"], ["pane-1", "pane-2"])).tiles).toEqual([]);
  });
});
