import { useLayoutEffect, useRef, type RefObject } from "react";
import type { ReturnPlace, TrailPlace } from "../../presentation/tasks";
import { isTypingTarget } from "../../ui/typingTarget";

/** The links of a card's row to the task `id`. Each wears `data-task`, and
 * each row its key in `data-row`. */
const linksTo = (row: Element, id: string) => Array.from(row.querySelectorAll<HTMLElement>("[data-task]")).filter((link) => link.dataset.task === id);

/** Where on the card the link `pressed` stands. */
export function placeOf(pressed: HTMLElement): Omit<TrailPlace, "openRuns"> {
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

/** In view, with the focus on it — unless the person is typing by then. How
 * far from the edge it stands is its `scroll-margin` (tasks.css). */
function land(link: HTMLElement) {
  link.scrollIntoView({ block: "nearest" });
  if (isTypingTarget(document.activeElement)) return;
  const button = link instanceof HTMLButtonElement ? link : link.querySelector("button");
  button?.focus({ preventScroll: true });
}

/** Frames a row asked for may take to be drawn and to stop moving. */
const LANDING_FRAMES = 30;

/**
 * A card come back to shows the link it was left by, once: when its details
 * are read, for most rows are not there before. A row out of the window is
 * asked of the list by `show`, and its link is taken once it stands still —
 * the list corrects its scroll as rows are measured.
 */
export function useReturn(card: RefObject<HTMLElement | null>, place: ReturnPlace | null, detailsRead: boolean, show: (row: string) => void) {
  const owed = useRef(place);
  useLayoutEffect(() => {
    const back = owed.current;
    if (back === null || !detailsRead) return;
    owed.current = null;
    const link = linkAt(card.current, back);
    if (link) {
      land(link);
      return;
    }
    show(back.row);
    let frames = LANDING_FRAMES;
    let stood: number | null = null;
    let frame = requestAnimationFrame(function look() {
      const drawn = linkAt(card.current, back);
      const top = drawn?.getBoundingClientRect().top ?? null;
      if (drawn && top === stood) return land(drawn);
      stood = top;
      if (--frames > 0) frame = requestAnimationFrame(look);
    });
    return () => cancelAnimationFrame(frame);
  }, [card, detailsRead, show]);
}
