import { useLayoutEffect, useRef, type RefObject } from "react";
import type { ReturnPlace, TrailPlace } from "../../presentation/tasks";
import { isTypingTarget } from "../../ui/typingTarget";

/** The links of a card's row to the task `id`. Each wears `data-task`, and
 * each row its key in `data-row`. */
const linksTo = (row: Element, id: string) => Array.from(row.querySelectorAll<HTMLElement>("[data-task]")).filter((link) => link.dataset.task === id);

/** Where on the card the link `pressed` stands. */
export function placeOf(pressed: HTMLElement): Omit<TrailPlace, "openLines"> {
  const row = pressed.closest<HTMLElement>("[data-row]");
  const links = row ? linksTo(row, pressed.dataset.task ?? "") : [];
  return { row: row?.dataset.row ?? "", nth: Math.max(0, links.indexOf(pressed)) };
}

/** The link at `place`, while its row is drawn. A text changed since may
 * hold fewer of them: the last one then. */
function linkAt(card: Element | null, { row, nth, link }: ReturnPlace): HTMLElement | null {
  const drawn = Array.from(card?.querySelectorAll<HTMLElement>("[data-row]") ?? []).find((one) => one.dataset.row === row);
  const links = drawn && link !== null ? linksTo(drawn, link) : [];
  return links[Math.min(nth, links.length - 1)] ?? null;
}

/** How far from the edge it stands is its `scroll-margin` (tasks.css). */
const intoView = (link: HTMLElement) => link.scrollIntoView({ block: "nearest" });

/** In view, with the focus on it — unless the person is typing by then. */
function land(link: HTMLElement) {
  intoView(link);
  if (isTypingTarget(document.activeElement)) return;
  const button = link instanceof HTMLButtonElement ? link : link.querySelector("button");
  button?.focus({ preventScroll: true });
}

/** Frames a link may take to be drawn and to stop moving, and the ones it
 * must not have moved in. */
const LANDING_FRAMES = 30;
const STILL_FRAMES = 2;

/**
 * A card come back to shows the link it was left by, once: when its details
 * are read, for most rows are not there before. A row out of the window is
 * asked of the list by `show`. Drawn at once or not, the link is landed on
 * only when it stands still: the rows are measured after they are drawn, and
 * a brief just read pushes down all that is under it.
 */
export function useReturn(card: RefObject<HTMLElement | null>, place: ReturnPlace | null, detailsRead: boolean, show: (row: string) => void) {
  const owed = useRef(place);
  useLayoutEffect(() => {
    const back = owed.current;
    if (back === null || !detailsRead) return;
    owed.current = null;
    const link = linkAt(card.current, back);
    if (link) intoView(link);
    let asked = false;
    let frames = LANDING_FRAMES;
    let still = 0;
    let stood: number | null = null;
    const ask = () => {
      asked = true;
      show(back.row);
    };
    if (!link) ask();
    let frame = requestAnimationFrame(function look() {
      const drawn = linkAt(card.current, back);
      // Drawn at first or not: a brief just read may have pushed its row out
      // of the window since.
      if (!drawn && !asked) ask();
      const top = drawn?.getBoundingClientRect().top ?? null;
      still = drawn && top === stood ? still + 1 : 0;
      if (drawn && still === STILL_FRAMES) return land(drawn);
      stood = top;
      if (--frames > 0) frame = requestAnimationFrame(look);
    });
    return () => cancelAnimationFrame(frame);
  }, [card, detailsRead, show]);
}
