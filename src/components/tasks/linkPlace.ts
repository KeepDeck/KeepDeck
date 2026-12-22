import type { LinkPlace } from "../../presentation/tasks";
import { isTypingTarget } from "../../ui/typingTarget";

/** The links of a card's row to the task `id`. Each wears `data-task`, and
 * each row its key in `data-row`. */
const linksTo = (row: Element, id: string) => Array.from(row.querySelectorAll<HTMLElement>("[data-task]")).filter((link) => link.dataset.task === id);

/** Where on the card the link `pressed`, to the task `link`, stands. */
export function placeOf(pressed: HTMLElement, link: string): LinkPlace {
  const row = pressed.closest<HTMLElement>("[data-row]");
  return { row: row?.dataset.row ?? "", link, nth: Math.max(0, row ? linksTo(row, link).indexOf(pressed) : 0) };
}

/** Gives the keyboard to the link at `place`, on a card come back to: unless
 * the person is typing by then, or it is not there any more. A text changed
 * since may hold fewer such links: the last one then. */
export function focusLink(card: Element | null, { row, link, nth }: LinkPlace): void {
  if (isTypingTarget(document.activeElement)) return;
  const drawn = Array.from(card?.querySelectorAll<HTMLElement>("[data-row]") ?? []).find((one) => one.dataset.row === row);
  const links = drawn ? linksTo(drawn, link) : [];
  const at: HTMLElement | undefined = links[Math.min(nth, links.length - 1)];
  const button = at instanceof HTMLButtonElement ? at : at?.querySelector("button");
  button?.focus({ preventScroll: true });
}
