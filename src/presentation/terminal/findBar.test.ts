import { describe, expect, it } from "vitest";
import type { Findings } from "../../ipc/generated/terminal/Findings";
import { closed, FIND_BAR, findBarKey, findBarView, givesBack, heard, opened, pressHoldsKeyboard, stepped, toggled, typed, type FindBar, type FindBarKeyFields } from "./findBar";

/** The `asked`th Find counted: `count` hits, `current` the one it stands on. */
function counted(asked: number, count: number, over: Partial<Extract<Findings, { kind: "counted" }>> = {}): Findings {
  return { kind: "counted", asked, query: "", count, current: count > 0 ? 1 : null, scanning: false, capped: false, ...over };
}

/** A bar open on `query`, typed, its Find answered with `count` hits. */
function searching(query: string, count: number, over: Partial<Extract<Findings, { kind: "counted" }>> = {}): FindBar {
  const { bar } = typed(opened(FIND_BAR).bar, query);
  return heard(bar, counted(bar.asked, count, { query, ...over }));
}

describe("the find bar's acts", () => {
  it("opens untouched, its field selected, and searches what it holds — or the selection the view offers in its place", () => {
    const { bar, search } = opened(FIND_BAR);
    expect(bar).toMatchObject({ open: true, touched: false, asked: 1, selects: 1 });
    expect(search).toEqual({ kind: "find", query: "", options: { matchCase: false, regex: false, wholeWord: false }, offered: true, asked: 1 });
  });

  it("searches each edit at once, as typed, offering nothing", () => {
    const first = typed(opened(FIND_BAR).bar, "f");
    const second = typed(first.bar, "fo");
    expect(second.bar).toMatchObject({ query: "fo", touched: true, asked: 3 });
    expect(second.search).toEqual({ kind: "find", query: "fo", options: FIND_BAR.options, offered: false, asked: 3 });
    // The field selects nothing of what is typed.
    expect(second.bar.selects).toBe(1);
  });

  it("searches the field's query again with a toggle flipped, the others as they were", () => {
    const { bar } = typed(opened(FIND_BAR).bar, "файл");
    const whole = toggled(bar, "wholeWord");
    expect(whole.search).toEqual({ kind: "find", query: "файл", options: { matchCase: false, regex: false, wholeWord: true }, offered: false, asked: 3 });
    const both = toggled(whole.bar, "matchCase");
    expect(both.bar.options).toEqual({ matchCase: true, regex: false, wholeWord: true });
    expect(toggled(both.bar, "wholeWord").bar.options).toEqual({ matchCase: true, regex: false, wholeWord: false });
  });

  it("steps older or newer only while there is a hit to move to", () => {
    const found = searching("x", 3);
    expect(stepped(found, "older")).toEqual({ bar: found, search: { kind: "older" } });
    expect(stepped(found, "newer").search).toEqual({ kind: "newer" });
    expect(stepped(searching("x", 0), "older").search).toBeNull();
    expect(stepped(opened(FIND_BAR).bar, "newer").search).toBeNull();
  });

  it("closes, ending the search, and keeps its query and toggles for the next opening, which searches them again", () => {
    const shut = closed(toggled(searching("x", 3), "regex").bar);
    expect(shut.search).toEqual({ kind: "end" });
    expect(shut.bar).toMatchObject({ open: false, findings: null, query: "x", options: { matchCase: false, regex: true, wholeWord: false } });
    expect(findBarView(shut.bar)).toBeNull();
    // A closed bar ends nothing more.
    expect(closed(shut.bar).search).toBeNull();
    const again = opened(shut.bar);
    expect(again.search).toEqual({ kind: "find", query: "x", options: { matchCase: false, regex: true, wholeWord: false }, offered: true, asked: again.bar.asked });
    expect(again.bar.touched).toBe(false);
  });
});

describe("what the find bar hears of its view's search", () => {
  it("takes its latest Find's findings and drops an earlier Find's", () => {
    const { bar } = typed(typed(opened(FIND_BAR).bar, "a").bar, "ab");
    expect(heard(bar, counted(2, 9, { query: "a" }))).toBe(bar);
    expect(heard(bar, counted(3, 4, { query: "ab" })).findings).toEqual(counted(3, 4, { query: "ab" }));
    expect(heard(bar, { kind: "refused", asked: 2, query: "a", refusal: "syntax" })).toBe(bar);
  });

  it("follows its latest Find's findings as they change — output read, the history read, a step taken", () => {
    const answered = searching("x", 3);
    const streaming = heard(answered, counted(answered.asked, 5, { query: "x", current: 2, scanning: true }));
    expect(findBarView(streaming)?.counter).toEqual({ text: "2/5+", tone: "count" });
    const read = heard(streaming, counted(answered.asked, 5, { query: "x", current: 2 }));
    expect(findBarView(read)?.counter).toEqual({ text: "2/5", tone: "count" });
  });

  it("shows, untouched, the query the view searched or refused — the selection it offered — selected; touched, what was typed", () => {
    const { bar } = opened(FIND_BAR);
    const offered = heard(bar, counted(1, 2, { query: "selected text" }));
    expect(offered).toMatchObject({ query: "selected text", selects: 2 });
    // The same query again selects nothing anew.
    expect(heard(offered, counted(1, 3, { query: "selected text" })).selects).toBe(2);
    const typedOver = typed(offered, "mine").bar;
    expect(heard(typedOver, counted(typedOver.asked, 1, { query: "other" })).query).toBe("mine");
    // A selection that is no pattern is refused beside its own text.
    const regex = opened(closed(toggled(typedOver, "regex").bar).bar).bar;
    const refused = heard(regex, { kind: "refused", asked: regex.asked, query: "a(", refusal: "syntax" });
    expect(refused).toMatchObject({ query: "a(", selects: regex.selects + 1 });
    expect(findBarView(refused)?.counter).toEqual({ text: "Invalid pattern", tone: "refused" });
  });

  it("closes on the view's own end of its latest Find's search, answered or not, but not on an earlier Find's", () => {
    const answered = searching("x", 1);
    expect(heard(answered, { kind: "ended", asked: answered.asked })).toMatchObject({ open: false, findings: null, query: "x" });
    // The screen switched before the view answered the latest Find.
    const unanswered = typed(answered, "xy").bar;
    expect(heard(unanswered, { kind: "ended", asked: unanswered.asked })).toMatchObject({ open: false, findings: null, query: "xy" });
    // Closed and opened again before the closing's end came back: that end
    // is the old search's.
    const reopened = opened(closed(answered).bar).bar;
    expect(heard(reopened, { kind: "ended", asked: answered.asked })).toBe(reopened);
    // Typed while the screen switched: the end came before the Find did.
    const retyped = typed(answered, "xy").bar;
    expect(heard(retyped, { kind: "ended", asked: answered.asked })).toBe(retyped);
  });

  it("hears nothing while closed", () => {
    const shut = closed(searching("x", 1)).bar;
    expect(heard(shut, counted(shut.asked, 5, { query: "x" }))).toBe(shut);
  });
});

describe("the find bar as it shows", () => {
  const counter = (bar: FindBar) => findBarView(bar)?.counter ?? null;

  it("counts the current hit, 1 the newest, of all — 0 while none is current, 0/0 with none — with + while the history is read or past the cap", () => {
    expect(counter(searching("x", 12, { current: 3 }))).toEqual({ text: "3/12", tone: "count" });
    expect(counter(searching("x", 12, { current: null }))).toEqual({ text: "0/12", tone: "count" });
    expect(counter(searching("x", 12, { current: 1, scanning: true }))).toEqual({ text: "1/12+", tone: "count" });
    expect(counter(searching("x", 100_000, { current: 1, capped: true }))).toEqual({ text: "1/100000+", tone: "count" });
    expect(counter(searching("x", 0))).toEqual({ text: "0/0", tone: "count" });
  });

  it("says Scanning… while nothing is found yet", () => {
    expect(counter(searching("x", 0, { scanning: true }))).toEqual({ text: "Scanning…", tone: "quiet" });
  });

  it("says why a query cannot be searched", () => {
    const bar = typed(opened(FIND_BAR).bar, "(").bar;
    expect(counter(heard(bar, { kind: "refused", asked: bar.asked, query: "(", refusal: "syntax" }))).toEqual({ text: "Invalid pattern", tone: "refused" });
    expect(counter(heard(bar, { kind: "refused", asked: bar.asked, query: "(", refusal: "tooBig" }))).toEqual({ text: "Pattern too large", tone: "refused" });
  });

  it("has no counter for an empty field, nor before the view answers", () => {
    expect(counter(typed(searching("x", 2), "").bar)).toBeNull();
    expect(counter(opened(FIND_BAR).bar)).toBeNull();
  });

  it("shows its query, its toggles in order with their state, its steps in order, whether it can step, and its words", () => {
    const view = findBarView(toggled(searching("x", 2), "regex").bar);
    expect(view?.query).toBe("x");
    expect(view?.toggles).toEqual([
      { option: "regex", glyph: ".*", label: "Regular expression", pressed: true },
      { option: "matchCase", glyph: "Aa", label: "Match case", pressed: false },
      { option: "wholeWord", glyph: "ab", label: "Whole word", pressed: false },
    ]);
    // Down to newer output, then up to older, each named by its way.
    expect(view?.steps).toEqual([
      { toward: "newer", arrow: "down", label: "Newer match" },
      { toward: "older", arrow: "up", label: "Older match" },
    ]);
    expect(view?.words).toEqual({ placeholder: "Find", field: "Find in terminal", close: "Close find" });
    expect(findBarView(searching("x", 2))?.canStep).toBe(true);
    expect(findBarView(searching("x", 0))?.canStep).toBe(false);
  });
});

describe("where the keyboard goes with the find bar", () => {
  it("goes back to the pane when the bar closes — by the person or by its view — with the keyboard in it or nowhere, and stays elsewhere", () => {
    const open = searching("x", 1);
    const shut = closed(open).bar;
    const ended = heard(open, { kind: "ended", asked: open.asked });
    for (const after of [shut, ended]) {
      expect(givesBack(open, after, "bar")).toBe(true);
      expect(givesBack(open, after, "none")).toBe(true);
      expect(givesBack(open, after, "elsewhere")).toBe(false);
    }
    // Nothing closed: it stays where it is.
    expect(givesBack(open, stepped(open, "older").bar, "bar")).toBe(false);
    expect(givesBack(shut, closed(shut).bar, "none")).toBe(false);
  });

  it("stays where it is on a press on the bar's buttons, and a press in the field is the field's", () => {
    expect(pressHoldsKeyboard(false)).toBe(true);
    expect(pressHoldsKeyboard(true)).toBe(false);
  });
});

describe("findBarKey — the keys of the bar, in its field or on its buttons", () => {
  const key = (over: Partial<FindBarKeyFields>): FindBarKeyFields => ({ code: "", key: "", keyCode: 0, shiftKey: false, altKey: false, ctrlKey: false, metaKey: false, isComposing: false, ...over });
  const enter = key({ code: "Enter", key: "Enter", keyCode: 13 });
  const cmdG = key({ code: "KeyG", key: "g", keyCode: 71, metaKey: true });
  const escape = key({ code: "Escape", key: "Escape", keyCode: 27 });
  const cmdF = key({ code: "KeyF", key: "f", keyCode: 70, metaKey: true });

  it("steps older on Enter and Cmd+G, newer on Shift+Enter, Alt+Enter and Shift+Cmd+G, by Cmd+G's physical key", () => {
    expect(findBarKey(enter, true)).toBe("older");
    expect(findBarKey({ ...enter, shiftKey: true }, true)).toBe("newer");
    expect(findBarKey({ ...enter, altKey: true }, true)).toBe("newer");
    expect(findBarKey(cmdG, true)).toBe("older");
    expect(findBarKey({ ...cmdG, shiftKey: true, key: "G" }, true)).toBe("newer");
    // The Russian layout's П is G's key.
    expect(findBarKey({ ...cmdG, key: "п" }, true)).toBe("older");
  });

  it("closes on Escape and opens again on Cmd+F, not on ⌃⌘F", () => {
    expect(findBarKey(escape, true)).toBe("close");
    expect(findBarKey(cmdF, true)).toBe("reopen");
    expect(findBarKey({ ...cmdF, ctrlKey: true }, true)).toBe("none");
  });

  it("on a button, closes on Escape and steps on Cmd+G, and leaves Enter to press it", () => {
    expect(findBarKey(escape, false)).toBe("close");
    expect(findBarKey(cmdG, false)).toBe("older");
    expect(findBarKey(cmdF, false)).toBe("reopen");
    expect(findBarKey(enter, false)).toBe("none");
    expect(findBarKey({ ...enter, shiftKey: true }, false)).toBe("none");
  });

  it("leaves a composing input method's Enter, a dead key and every other key to the field", () => {
    expect(findBarKey({ ...enter, isComposing: true }, true)).toBe("none");
    expect(findBarKey({ ...enter, altKey: true, isComposing: true }, true)).toBe("none");
    expect(findBarKey({ ...enter, keyCode: 229 }, true)).toBe("none");
    expect(findBarKey({ ...cmdG, ctrlKey: true }, true)).toBe("none");
    expect(findBarKey({ ...enter, metaKey: true }, true)).toBe("none");
    expect(findBarKey(key({ code: "KeyA", key: "a", keyCode: 65 }), true)).toBe("none");
    expect(findBarKey(key({ code: "KeyA", key: "a", keyCode: 65, metaKey: true }), true)).toBe("none");
  });
});
