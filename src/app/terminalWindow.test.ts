import { describe, expect, it, vi } from "vitest";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { Entry } from "../ipc/generated/terminal/Entry";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import type { Claim } from "../ipc/terminal";
import { createTerminalWindow } from "./terminalWindow";

const CLAIMED: Claim = { kind: "claimed", marker: { width: 4, height: 2, period: 3 } };

/** A window over doors a case drives: the claim answered when the case says,
 * the facts told through the channel the claim was handed, the setting as
 * the case sets it, and every reader recorded. */
function rig(panes: Record<SessionId, string> = {}) {
  let tell: (fact: TerminalFact) => void = () => {};
  let answer: (claim: Claim) => void = () => {};
  let fail: (thrown: unknown) => void = () => {};
  const claim = vi.fn((onFact: (fact: TerminalFact) => void) => {
    tell = onFact;
    return new Promise<Claim>((resolve, reject) => {
      answer = resolve;
      fail = reject;
    });
  });
  const history = vi.fn((_rows: number) => Promise.resolve());
  let scrollback: number | null = 10_000;
  const settingsListeners = new Set<() => void>();
  const launched = vi.fn((_session: SessionId) => {});
  const entered = vi.fn((_paneId: string, _entry: Entry) => {});
  const terminals = createTerminalWindow({
    claim,
    history,
    scrollback: {
      current: () => scrollback,
      subscribe(listener) {
        settingsListeners.add(listener);
        return () => settingsListeners.delete(listener);
      },
    },
    sessions: { launched, paneOf: (session) => panes[session] ?? null },
    entered,
  });
  return {
    terminals,
    claim,
    history,
    launched,
    entered,
    tell: (fact: TerminalFact) => tell(fact),
    answer: (claimed: Claim) => answer(claimed),
    fail: (thrown: unknown) => fail(thrown),
    setScrollback(rows: number | null) {
      scrollback = rows;
      for (const listener of [...settingsListeners]) listener();
    },
  };
}

/** Let the promise callbacks queued so far run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("the page life's terminal window", () => {
  it("claims the window's terminals once, and says the answer to whatever waits for it", async () => {
    const r = rig();
    let answered: Claim | null | undefined;
    void r.terminals.claimed().then((claimed) => (answered = claimed));
    const first = r.terminals.claim();
    const second = r.terminals.claim();
    await settle();
    // A launch waits on the answer: nothing before it.
    expect(answered).toBeUndefined();
    r.answer(CLAIMED);
    expect(await first).toEqual(CLAIMED);
    expect(await second).toEqual(CLAIMED);
    expect(answered).toEqual(CLAIMED);
    expect(r.claim).toHaveBeenCalledOnce();
  });

  it("answers a claim that did not go through as none, so what waits goes on", async () => {
    const r = rig();
    const claimed = r.terminals.claim();
    r.fail(new Error("no core"));
    expect(await claimed).toBeNull();
    expect(await r.terminals.claimed()).toBeNull();
  });

  it("keeps every fact and hands it to every reader, after it is kept", () => {
    const r = rig();
    void r.terminals.claim();
    const seen: [TerminalFact, string | undefined][] = [];
    r.terminals.subscribe((fact) => seen.push([fact, r.terminals.facts().titles.get(3)]));
    const leaving = vi.fn();
    r.terminals.subscribe(leaving)();
    r.tell({ kind: "title", session: 3, title: "claude: fix" });
    expect(seen).toEqual([[{ kind: "title", session: 3, title: "claude: fix" }, "claude: fix"]]);
    expect(leaving).not.toHaveBeenCalled();
  });

  it("tells only the readers of the title that changed, including its removal", () => {
    const r = rig();
    void r.terminals.claim();
    const seen: (string | undefined)[] = [];
    const read = () => seen.push(r.terminals.facts().titles.get(3));
    const stop = r.terminals.subscribeTitle(3, read);
    const all: string[] = [];
    r.terminals.subscribe((fact) => all.push(fact.kind));
    r.tell({ kind: "title", session: 3, title: "first" });
    r.tell({ kind: "title", session: 3, title: "first" });
    r.tell({ kind: "title", session: 4, title: "other" });
    r.tell({ kind: "caret", view: 3, col: 1, row: 0 });
    const remaining: (string | undefined)[] = [];
    r.terminals.subscribeTitle(3, () => remaining.push(r.terminals.facts().titles.get(3)));
    r.tell({ kind: "title", session: 3, title: "" });
    stop();
    r.tell({ kind: "freed", session: 3 });
    expect(seen).toEqual(["first", ""]);
    expect(remaining).toEqual(["", undefined]);
    expect(all).toEqual(["title", "title", "title", "caret", "title", "freed"]);
  });

  it("tells the session registry when a session's program first spoke", () => {
    const r = rig();
    void r.terminals.claim();
    r.tell({ kind: "launched", session: 5 });
    expect(r.launched).toHaveBeenCalledExactlyOnceWith(5);
  });

  it("puts what a person entered on the lane of the pane whose session it was", () => {
    const r = rig({ 5: "pane-5" });
    void r.terminals.claim();
    r.tell({ kind: "entered", session: 5, entry: { kind: "key", navigation: false } });
    r.tell({ kind: "entered", session: 5, entry: { kind: "text" } });
    // A session no pane runs in enters nothing on any pane's lane.
    r.tell({ kind: "entered", session: 9, entry: { kind: "text" } });
    expect(r.entered.mock.calls).toEqual([
      ["pane-5", { kind: "key", navigation: false }],
      ["pane-5", { kind: "text" }],
    ]);
  });

  it("sends the history's limit once claimed, and again on every change of it", async () => {
    const r = rig();
    // Before the claim, a change sends nothing: the terminals are not ours.
    r.setScrollback(20_000);
    expect(r.history).not.toHaveBeenCalled();
    void r.terminals.claim();
    r.answer(CLAIMED);
    await settle();
    expect(r.history.mock.calls).toEqual([[20_000]]);
    r.history.mockRejectedValueOnce(new Error("delivery failed"));
    r.setScrollback(30_000);
    await settle();
    r.setScrollback(30_000);
    await settle();
    // A settings change that leaves the limit as it was sends nothing.
    r.setScrollback(30_000);
    // Nor does settings that are not in.
    r.setScrollback(null);
    expect(r.history.mock.calls).toEqual([[20_000], [30_000], [30_000]]);
  });

  it("sends no history when the claim was refused", async () => {
    const r = rig();
    void r.terminals.claim();
    r.answer({ kind: "refused", code: "noThread" });
    await settle();
    r.setScrollback(30_000);
    expect(r.history).not.toHaveBeenCalled();
  });

  it("hears nothing more once its page life is gone", async () => {
    const r = rig();
    void r.terminals.claim();
    r.answer(CLAIMED);
    await settle();
    const listener = vi.fn();
    r.terminals.subscribe(listener);
    r.terminals.dispose();
    r.tell({ kind: "launched", session: 5 });
    r.setScrollback(40_000);
    expect(listener).not.toHaveBeenCalled();
    expect(r.launched).not.toHaveBeenCalled();
    expect(r.history.mock.calls).toEqual([[10_000]]);
  });
});
