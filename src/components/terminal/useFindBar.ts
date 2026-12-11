import { useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type RefObject } from "react";
import type { Findings } from "../../ipc/generated/terminal/Findings";
import type { Search } from "../../ipc/generated/terminal/Search";
import { closed, FIND_BAR, findBarKey, findBarView, givesBack, heard, opened, pressHoldsKeyboard, stepped, toggled, typed, type FindBar, type FindBarKeyboard, type FindBarStep, type FindBarView, type FindOption } from "../../presentation/terminal/findBar";

/** A hole's find bar, held: what it shows — none while closed — the ref of
 * its root, the acts its field and buttons emit, a key in it, a press on
 * it, and the hole's two calls on it: Cmd+F in the hole, and what the
 * hole's view tells of its search. */
export interface FindBarHold {
  view: FindBarView | null;
  root: RefObject<HTMLDivElement | null>;
  type(query: string): void;
  toggle(option: FindOption): void;
  step(toward: "older" | "newer"): void;
  close(): void;
  key(event: KeyboardEvent<HTMLElement>): void;
  press(event: MouseEvent<HTMLElement>): void;
  find(): void;
  found(findings: Findings): void;
}

/**
 * The find bar of a hole: its state, each act's search sent through
 * `search` — the hole's view's — its field (`field`) focused with its text
 * selected at each opening and each query its view searched in the field's
 * place, and the keyboard handed back to the pane (`giveBack`) as the
 * presentation says. It reads where the keyboard is and carries out what
 * the presentation decides of it.
 */
export function useFindBar(search: (search: Search) => void, field: RefObject<HTMLInputElement | null>, giveBack: () => void): FindBarHold {
  const [bar, setBar] = useState(FIND_BAR);
  // The bar each act starts from: the last one set, rendered or not.
  const latest = useRef(bar);
  const root = useRef<HTMLDivElement | null>(null);
  const sends = useRef(search);
  sends.current = search;
  const gives = useRef(giveBack);
  gives.current = giveBack;

  /** Where the keyboard is: in the bar, nowhere, or elsewhere. */
  function keyboard(): FindBarKeyboard {
    const active = document.activeElement;
    if (active === null || active === document.body) return "none";
    return root.current?.contains(active) === true ? "bar" : "elsewhere";
  }

  /** An act applied: its bar set, its search sent, and the keyboard handed
   * back to the pane when the presentation says — read before the bar,
   * and the keyboard in it, may go. */
  function apply({ bar: next, search: sent }: FindBarStep): void {
    settle(next);
    if (sent !== null) sends.current(sent);
  }

  function settle(next: FindBar): void {
    const back = givesBack(latest.current, next, keyboard());
    latest.current = next;
    setBar(next);
    if (back) gives.current();
  }

  const find = () => apply(opened(latest.current));
  const close = () => apply(closed(latest.current));
  const step = (toward: "older" | "newer") => apply(stepped(latest.current, toward));

  useLayoutEffect(() => {
    if (bar.selects === 0) return;
    field.current?.focus({ preventScroll: true });
    field.current?.select();
  }, [bar.selects, field]);

  return {
    view: findBarView(bar),
    root,
    type: (query) => apply(typed(latest.current, query)),
    toggle: (option) => apply(toggled(latest.current, option)),
    step,
    close,
    key(event) {
      const verb = findBarKey(event.nativeEvent, event.target === field.current);
      if (verb === "none") return;
      event.preventDefault();
      event.stopPropagation();
      if (verb === "close") close();
      else if (verb === "reopen") find();
      else step(verb);
    },
    press(event) {
      if (pressHoldsKeyboard(event.target === field.current)) event.preventDefault();
    },
    find,
    found: (findings) => settle(heard(latest.current, findings)),
  };
}
