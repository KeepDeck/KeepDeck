import { PATH_ROW_KEY, type LinkPlace } from "../../presentation/tasks";

/** The links of a card's row to the task `id`. Each wears `data-task`, and
 * each row its key in `data-row`. */
const linksTo = (row: Element, id: string) => Array.from(row.querySelectorAll<HTMLElement>("[data-task]")).filter((link) => link.dataset.task === id);

/** Where on the card the link `pressed`, to the task `link`, stands. */
export function placeOf(pressed: HTMLElement, link: string): LinkPlace {
  const row = pressed.closest<HTMLElement>("[data-row]");
  return { row: row?.dataset.row ?? "", link, nth: Math.max(0, row ? linksTo(row, link).indexOf(pressed) : 0) };
}

/** Gives the keyboard to the link at `place`, on a card come back to: only from
 * the card itself or from nowhere, for by then the person may be typing or in
 * a menu; and not when it is not there any more. A text changed since may hold
 * fewer such links: the last one then. */
export function focusLink(card: Element | null, { row, link, nth }: LinkPlace): void {
  const held = document.activeElement;
  if (held && !held.contains(card) && !held.matches(".tasks__detail-body")) return;
  const drawn = Array.from(card?.querySelectorAll<HTMLElement>("[data-row]") ?? []).find((one) => one.dataset.row === row);
  const links = drawn ? linksTo(drawn, link) : [];
  const at: HTMLElement | undefined = links[Math.min(nth, links.length - 1)];
  at?.focus({ preventScroll: true });
  // The path of parents scrolls by itself, in the card's head: what is under it stands as it was.
  if (row === PATH_ROW_KEY) at?.scrollIntoView({ block: "nearest" });
}
