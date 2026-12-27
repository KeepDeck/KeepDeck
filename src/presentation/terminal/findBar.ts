import type { Findings } from "../../ipc/generated/terminal/Findings";
import type { Refusal } from "../../ipc/generated/terminal/Refusal";
import type { Search } from "../../ipc/generated/terminal/Search";
import type { SearchOptions } from "../../ipc/generated/terminal/SearchOptions";
import { isCmdChord, isFindChord } from "../chords";
import { composes } from "@keepdeck/ui-kit/composing";
import type { KeyEventFields } from "./keyClassifier";

/**
 * A terminal hole's find bar, the one owner of its decisions and its words:
 * when it opens and closes, which search each of its acts asks of the
 * hole's view, which of the view's findings it hears, what its field holds,
 * and what its counter says. Every act answers the bar it leaves and the
 * search to send, if any; the view's findings answer the bar alone.
 */

/** One of a search's toggles. */
export type FindOption = keyof SearchOptions;

/** What the view said of one of the bar's Finds: its count, or its
 * refusal. */
type Answer = Exclude<Findings, { kind: "ended" }>;

/** A find bar as it stands. */
export interface FindBar {
  open: boolean;
  /** What the field holds: what the person typed, or — until they type
   * after it opens — what the view searched, the selection it offered. */
  query: string;
  options: SearchOptions;
  /** What the view said of the bar's latest Find — or of one before it,
   * until the latest is answered; none while it is closed. */
  findings: Answer | null;
  /** The person typed since it opened. */
  touched: boolean;
  /** How many Finds it asked: the latest's number. */
  asked: number;
  /** How many times its field's text was put before the person whole — at
   * each opening, and each query the view searched in its place — for the
   * field to select. */
  selects: number;
}

/** A bar after an act: the bar, and the search the act asks of the view. */
export interface FindBarStep {
  bar: FindBar;
  search: Search | null;
}

/** A bar that never opened: an empty field, every toggle off. */
export const FIND_BAR: FindBar = {
  open: false,
  query: "",
  options: { matchCase: false, regex: false, wholeWord: false },
  findings: null,
  touched: false,
  asked: 0,
  selects: 0,
};

/** `bar`'s next Find, of what its field holds — for the selection's text
 * instead, when it is `offered`. */
function find(bar: FindBar, offered: boolean): FindBarStep {
  const asked = bar.asked + 1;
  return { bar: { ...bar, asked }, search: { kind: "find", query: bar.query, options: bar.options, offered, asked } };
}

/** Whether `bar` has a hit to move to. */
function canStep(bar: FindBar): boolean {
  return bar.open && bar.findings?.kind === "counted" && bar.findings.count > 0;
}

/** Cmd+F: the bar opens — or, open, opens again — untouched, its field's
 * text selected, and searches what it holds, or the view's selection in its
 * place, with its toggles as they were. */
export function opened(bar: FindBar): FindBarStep {
  return find({ ...bar, open: true, touched: false, selects: bar.selects + 1 }, true);
}

/** The person typed `query`: it is searched as typed, each edit at once. */
export function typed(bar: FindBar, query: string): FindBarStep {
  return find({ ...bar, query, touched: true }, false);
}

/** A toggle flipped: the field's query is searched again with it. */
export function toggled(bar: FindBar, option: FindOption): FindBarStep {
  return find({ ...bar, options: { ...bar.options, [option]: !bar.options[option] } }, false);
}

/** A step to the next hit `toward` older or newer: asked only when there is
 * a hit to move to. */
export function stepped(bar: FindBar, toward: "older" | "newer"): FindBarStep {
  return { bar, search: canStep(bar) ? { kind: toward } : null };
}

/** The bar closes, and its search ends — its query and toggles kept for the
 * next opening. */
export function closed(bar: FindBar): FindBarStep {
  if (!bar.open) return { bar, search: null };
  return { bar: { ...bar, open: false, findings: null }, search: { kind: "end" } };
}

/**
 * What the view told of its search. Findings of an earlier Find are past.
 * Untouched, the field shows the query the view searched or refused — the
 * selection it offered — selected. The end of the latest Find's search —
 * the view ended it as its screen switched, answered or not — closes the
 * bar; the end of an earlier Find's is past: the latest replaced that
 * search.
 */
export function heard(bar: FindBar, findings: Findings): FindBar {
  if (!bar.open) return bar;
  if (findings.kind === "ended") return findings.asked < bar.asked ? bar : { ...bar, open: false, findings: null };
  if (findings.asked !== bar.asked) return bar;
  if (bar.touched || findings.query === bar.query) return { ...bar, findings };
  return { ...bar, findings, query: findings.query, selects: bar.selects + 1 };
}

/** Where the keyboard is as the bar changes: in the bar — its field or one
 * of its buttons — nowhere, or elsewhere on the page. */
export type FindBarKeyboard = "bar" | "none" | "elsewhere";

/** Whether the keyboard goes back to the pane as the bar went from
 * `before` to `after`: when it closed — by the person or by its view — with
 * the keyboard in it or nowhere; held elsewhere, it stays there. */
export function givesBack(before: FindBar, after: FindBar, keyboard: FindBarKeyboard): boolean {
  return before.open && !after.open && keyboard !== "elsewhere";
}

/** Whether a press on the bar leaves the keyboard where it is: on anything
 * but its field (`onField`) — a toggle, a step, the close — so the person
 * types on in the field after it; a press in the field is the field's. */
export function pressHoldsKeyboard(onField: boolean): boolean {
  return !onField;
}

/** How the counter reads: a count, a quiet word, or a refusal. */
export type FindCounterTone = "count" | "quiet" | "refused";

/** One of the field's toggles, as the bar shows it. */
export interface FindToggle {
  option: FindOption;
  glyph: string;
  label: string;
  pressed: boolean;
}

/** One of the bar's steps, as it shows: the way it moves, its arrow — down
 * to newer output, up to older — and its label. */
export interface FindStep {
  toward: "older" | "newer";
  arrow: "down" | "up";
  label: string;
}

/** An open bar, as it shows: its field, its toggles in order, its counter —
 * none for an empty field or before the view answers — its steps in order,
 * whether they have a hit to move to, and its words. */
export interface FindBarView {
  query: string;
  toggles: FindToggle[];
  counter: { text: string; tone: FindCounterTone } | null;
  steps: readonly FindStep[];
  canStep: boolean;
  words: typeof WORDS;
}

const WORDS = {
  placeholder: "Find",
  field: "Find in terminal",
  close: "Close find",
};

const TOGGLES: readonly Omit<FindToggle, "pressed">[] = [
  { option: "regex", glyph: ".*", label: "Regular expression" },
  { option: "matchCase", glyph: "Aa", label: "Match case" },
  { option: "wholeWord", glyph: "ab", label: "Whole word" },
];

const STEPS: readonly FindStep[] = [
  { toward: "newer", arrow: "down", label: "Newer match" },
  { toward: "older", arrow: "up", label: "Older match" },
];

const REFUSED: Record<Refusal, string> = { syntax: "Invalid pattern", tooBig: "Pattern too large" };

/** The counter: the current hit's place, 1 the newest, of the count — 0
 * while none is current, "0/0" with no hit — and "+" while the history is
 * still read; "Scanning…" while nothing is found yet; once it is read, with
 * or without a hit, "incomplete" beside them when lines of it could not be;
 * the refusal of a query the view cannot search. */
function counter(bar: FindBar): FindBarView["counter"] {
  const { findings } = bar;
  if (bar.query === "" || findings === null) return null;
  if (findings.kind === "refused") return { text: REFUSED[findings.refusal], tone: "refused" };
  const { count, current, scanning, incomplete } = findings;
  if (count === 0 && scanning) return { text: "Scanning…", tone: "quiet" };
  const place = `${current ?? 0}/${count}`;
  if (scanning) return { text: `${place}+`, tone: "count" };
  return { text: incomplete ? `${place} · incomplete` : place, tone: "count" };
}

/** `bar` as it shows: none while it is closed. */
export function findBarView(bar: FindBar): FindBarView | null {
  if (!bar.open) return null;
  return {
    query: bar.query,
    toggles: TOGGLES.map((toggle) => ({ ...toggle, pressed: bar.options[toggle.option] })),
    counter: counter(bar),
    steps: STEPS,
    canStep: canStep(bar),
    words: WORDS,
  };
}

/** What a key in the bar does. */
export type FindBarKey = "older" | "newer" | "close" | "reopen" | "none";

/** The fields of a key event the bar reads. */
export type FindBarKeyFields = Pick<KeyEventFields, "code" | "key" | "keyCode" | "shiftKey" | "altKey" | "ctrlKey" | "metaKey" | "isComposing">;

/**
 * A key in the bar, in its field (`inField`) or on one of its buttons:
 * Enter in the field and Cmd+G step older, Shift+Enter or Alt+Enter in the
 * field and Shift+Cmd+G newer, Escape closes, Cmd+F opens again; anything
 * else — Enter on a button, which presses it, and any key while an input
 * method or a dead key composes, whose Enter picks a candidate — is left
 * to what has the keyboard.
 */
export function findBarKey(event: FindBarKeyFields, inField: boolean): FindBarKey {
  if (composes(event)) return "none";
  if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
    if (!inField) return "none";
    return event.shiftKey || event.altKey ? "newer" : "older";
  }
  if (isCmdChord(event, "KeyG")) return event.shiftKey ? "newer" : "older";
  if (event.key === "Escape") return "close";
  if (isFindChord(event)) return "reopen";
  return "none";
}
