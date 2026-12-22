/**
 * Carries out where the keyboard goes: what the screen answers to an act
 * (`FocusTarget`), and Tab between the open row and its card. It decides
 * nothing; it knows where on the page each place is.
 */
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { FocusHow } from "@keepdeck/ui-kit/focusShown";
import { leftItsPlace, rowToFocus, tabAcross, type FocusTarget, type ListItem, type ScreenAction, type TabEdge } from "../../presentation/tasks";
import { tabStops } from "../../ui/focusTrap";
import { isBehindModalLayer } from "../../ui/inertBackground";

/** The row the list is asked to give the keyboard, until it has. A new
 * object is a new ask. */
export interface RowFocus {
  key: string;
  how: FocusHow;
}

interface Owed {
  target: FocusTarget;
  /** It was not on the page when first looked for: it takes the keyboard
   * only if nothing else has by the time it is. */
  waits: boolean;
}

const at = (surface: HTMLElement, selector: string) => surface.querySelector<HTMLElement>(selector);
const CARD = ".tasks__detail";
const CARD_BODY = ".tasks__detail-body";
const LIST = ".tasks__list";
const FILTER = ".tasks__filter, .tasks__add-filter";
const SEARCH = ".tasks__search";
const OPEN_ROW = '.tasks__row-open[aria-pressed="true"]';

/** What the person used last: the keyboard — then a ring shows where the
 * focus went — or the pointer, and the button it pressed: WebKit gives that
 * one no focus. Nothing yet in a dialog just opened: whether by a key,
 * WebKit knows. */
function useLastUsed(): { byKey: RefObject<boolean | undefined>; pressed: RefObject<HTMLElement | null> } {
  const byKey = useRef<boolean | undefined>(undefined);
  const pressed = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const onKey = () => {
      byKey.current = true;
      pressed.current = null;
    };
    const onPointer = (event: PointerEvent) => {
      byKey.current = false;
      pressed.current = event.target instanceof Element ? event.target.closest("button") : null;
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointer, true);
    };
  }, []);
  return { byKey, pressed };
}

/** `opensOn` is the task the dialog is opened on, or null: the keyboard
 * starts on its card, else on the list. */
export function useBoardFocus(surface: RefObject<HTMLElement | null>, opensOn: string | null) {
  const owed = useRef<Owed | null>({ target: opensOn === null ? { at: "list" } : { at: "card", id: opensOn }, waits: false });
  const opener = useRef<HTMLElement | null>(null);
  const named = useRef<HTMLElement | null>(null);
  const { byKey, pressed } = useLastUsed();
  const [rowFocus, setRowFocus] = useState<RowFocus | null>(null);

  /** Before `action` runs: the control something is opened over the dialog
   * by gets the keyboard back, and so does the name in the list a task is
   * opened by. A window opened from another keeps the first one's. */
  const note = useCallback(
    (action: ScreenAction) => {
      if (action.type !== "openLayer" && action.type !== "askRestore" && action.type !== "open") return;
      if (isBehindModalLayer(surface.current)) return;
      const inside = [document.activeElement, pressed.current].filter((el): el is HTMLElement => el instanceof HTMLElement && surface.current?.contains(el) === true);
      (action.type === "open" ? named : opener).current = inside.find((el) => el.matches("button")) ?? inside[0] ?? null;
    },
    [surface, pressed],
  );
  const owe = useCallback((target: FocusTarget | undefined) => {
    if (target) owed.current = { target, waits: false };
  }, []);
  const onRowFocused = useCallback(() => setRowFocus(null), []);
  return { owed, opener, named, byKey, rowFocus, setRowFocus, onRowFocused, note, owe };
}

/**
 * Gives the keyboard to what it is owed, once that is on the page — in the
 * layout phase, so no frame is painted without it. `listItems` and `openId`
 * are the list, known by `listedAs`, and the open task as drawn. Returns the
 * dialog's Tab.
 */
export function useFocusCarried(
  surface: RefObject<HTMLElement | null>,
  { owed, opener, named, byKey, setRowFocus }: ReturnType<typeof useBoardFocus>,
  listItems: readonly ListItem[],
  listedAs: string | null,
  openId: string | null,
): (event: KeyboardEvent<HTMLElement>) => void {
  // The list as the open task's row last had the place in it that the person
  // opened it at, or came to: where to look for the nearest once it is gone
  // from there.
  const seen = useRef({ items: listItems, listedAs, openId });
  const how = (): FocusHow => ({ preventScroll: true, ...(byKey.current !== undefined && { focusVisible: byKey.current }) });
  const focusRow = (key: string) => setRowFocus({ key, how: how() });

  useLayoutEffect(() => {
    const ask = owed.current;
    const box = surface.current;
    if (ask && box) {
      const active = document.activeElement;
      if (isBehindModalLayer(box) || (ask.waits && active !== null && active !== box && box.contains(active))) owed.current = null;
      else if (carry(box, ask.target)) owed.current = null;
      else ask.waits = true;
    }
    const inPlace = openId === null || listItems.some((item) => item.kind === "row" && item.key === openId && item.mark === null);
    const left = openId !== null && seen.current.openId === openId && seen.current.listedAs === listedAs && leftItsPlace(seen.current.items, listItems, openId);
    if (inPlace && !left) seen.current = { items: listItems, listedAs, openId };
  });

  /** Whether `target` was on the page, and has the keyboard. */
  function carry(box: HTMLElement, target: FocusTarget): boolean {
    const take = (el: HTMLElement | null, by = how()) => {
      el?.focus(by);
      return el !== null && document.activeElement === el;
    };
    // A ring round half the window reads as a fault: the card's body, given
    // the keyboard by the app, shows none. A Tab to it does.
    const takeCard = () => take(at(box, CARD_BODY), { preventScroll: true, focusVisible: false });
    const takeBoard = () => (openId === null ? take(at(box, LIST)) : takeCard());
    // One hidden from a reader is a picture of the control, never the
    // keyboard's (the list's pinned heading).
    const takeBack = (from: HTMLElement | null) => (from !== null && box.contains(from) && from.closest("[aria-hidden]") === null && take(from)) || takeBoard();
    switch (target.at) {
      case "row": {
        const key = at(box, LIST) ? rowToFocus(seen.current.items, listItems, target) : null;
        if (key === null) return takeBoard();
        focusRow(key);
        return true;
      }
      case "card":
        return openId === target.id && takeCard();
      case "list":
        return take(at(box, LIST));
      case "opener":
        return takeBack(opener.current);
      case "pressed":
        return takeBack(named.current);
      case "filter":
        return take(at(box, FILTER));
      case "form":
        return true;
      case "search": {
        // A window with no board to search has no field.
        const field = box.querySelector<HTMLInputElement>(SEARCH);
        if (take(field)) field?.select();
        return true;
      }
    }
  }

  return (event) => {
    const box = surface.current;
    const from = event.target;
    if (event.key !== "Tab" || !box || !(from instanceof HTMLElement) || !box.contains(from)) return;
    const card = at(box, CARD);
    if (!card || openId === null) return;
    const edge: TabEdge | null = from.matches(OPEN_ROW) ? "open-row" : from.matches(CARD_BODY) || tabStops(card)[0] === from ? "card-edge" : null;
    const to = tabAcross(edge, event.shiftKey);
    // A row folded or filtered away is no place to go back to.
    if (to === null || (to === "row" && !(at(box, LIST) && listItems.some((item) => item.key === openId)))) return;
    event.preventDefault();
    event.stopPropagation();
    if (to === "row") focusRow(openId);
    else at(box, CARD_BODY)?.focus(how());
  };
}
