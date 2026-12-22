import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { composes } from "@keepdeck/ui-kit/composing";
import { listStep } from "@keepdeck/ui-kit/listCursor";
import { noAutoCorrect } from "./inputProps";
import { CheckIcon } from "./icons";
import { ModalOverlay } from "./ModalOverlay";
import {
  clampCursor,
  firstCursor,
  paletteItemClassName,
  paletteKeys,
  paletteRowHeight,
  paletteRows,
  pressOf,
  type PaletteItem,
  type PaletteRow,
  type PaletteSection,
} from "./paletteRows";
import { useEscape } from "./useEscape";

export type { PaletteItem, PaletteSection } from "./paletteRows";

const rowKey = (row: PaletteRow) => row.key;

interface CommandPaletteProps {
  /** What it is for — its name to a screen reader. */
  label: string;
  /** The search field's prompt, which says what is being picked
   * ("Find a task task-5 waits on…"). */
  placeholder: string;
  /** The text typed, and what it leaves: both the caller's, so a caller may
   * offer a row made of the text. */
  text: string;
  onText(text: string): void;
  /** What the rows were searched by: the text, or as the caller reads it.
   * Another search is another list, and the highlight starts anew. */
  search: string;
  /** The rows of `text` are on their way: those shown are an older text's,
   * and a press on them does nothing. */
  waiting: boolean;
  /** Every row there is to offer was read. Until then the highlight has no
   * place of its own: it starts anew on the rows that come. */
  read: boolean;
  sections: readonly PaletteSection[];
  /** What it says when no row is left. */
  empty: string;
  /** What else the foot says over its keys: a refusal, a limit. */
  note: string | null;
  /** Several at once: a press adds or takes off and the window stays. Else
   * it closes on the pick, and a press on the one chosen picks nothing. */
  several: boolean;
  onPick(item: PaletteItem): void;
  onClose(): void;
}

/**
 * Pick out of many, the way Linear's palette does: a panel at the top of
 * the screen, a search field first, the rows under it in their sections,
 * a foot that names the keys. The arrows walk every section as one list,
 * Enter or a click presses a row (`pressOf`); Escape or a press outside
 * closes it. One for every kind of pick — what is offered, in which
 * sections, and what a text leaves of it is the caller's.
 */
export function CommandPalette({ label, placeholder, text, onText, search, waiting, read, sections, empty, note, several, onPick, onClose }: CommandPaletteProps) {
  const surface = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  /** Where the highlight stands, and in the list of which search: none yet
   * for another, until there is a row to start on. */
  const [highlight, setHighlight] = useState<{ search: string; at: number } | null>(null);
  const moveTo = (at: number) => setHighlight({ search, at });
  /** The field names the highlighted row only while the window has it on
   * the page — a row scrolled out by hand is gone, and the field must not
   * name an element that is not there. Written by the row itself as it
   * mounts and leaves: no state, so no render the list's anchoring would
   * answer by scrolling back. */
  const nameActive = (row: HTMLElement | null) => {
    if (row) field.current?.setAttribute("aria-activedescendant", row.id);
    else field.current?.removeAttribute("aria-activedescendant");
  };
  const listId = useId();
  useEscape(onClose, true, surface);
  // The keyboard goes back where it came from once the palette is done —
  // the + that opened it — when that is still on screen. Read as the first
  // render runs: by the effects, the overlay has made it inert and blurred.
  const [opener] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));
  useLayoutEffect(() => {
    field.current?.focus();
    return () => {
      // After the overlay has let the background go: until then the
      // opener is inert and takes no focus.
      queueMicrotask(() => {
        // And while nothing nearer has it: the page may know a better
        // place, what the pick put where the opener was.
        if (opener?.isConnected && document.activeElement?.contains(opener)) opener.focus();
      });
    };
  }, [opener]);

  // What is shown, and where the highlight stands, are paletteRows' and
  // the cursor rules' to say.
  const { rows, count } = paletteRows(sections);
  const held = highlight?.search === search ? highlight.at : null;
  const first = firstCursor(sections, several, search);
  // Held from the first rows read on: a mark that comes later moves no
  // highlight.
  if (held === null && read && count > 0) moveTo(first);
  const cursor = clampCursor(held ?? first, count);
  const optionId = (index: number) => `${listId}-option-${index}`;
  const highlighted = rows.find((row) => row.kind === "item" && row.at === cursor);

  const press = (item: PaletteItem) => {
    if (waiting) return;
    const { closes, picks } = pressOf(item, several);
    // Closed first: what the pick opens in its place must stay open.
    if (closes) onClose();
    if (picks) onPick(item);
    // The text stays, and the next word replaces it.
    if (!closes) field.current?.select();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      moveTo(listStep(event.key, cursor, count) ?? 0);
    } else if (event.key === "Enter") {
      // An IME's Enter confirms what is being composed — it picks nothing.
      if (composes(event.nativeEvent)) return;
      event.preventDefault();
      // Held down, it would add and take off by turns.
      if (!event.repeat && highlighted?.kind === "item") press(highlighted.item);
    }
  };

  return (
    <ModalOverlay>
      <div
        className="palette__backdrop"
        onMouseDown={(event) => {
          // A press on the backdrop, not inside the panel, closes it.
          if (event.target === event.currentTarget) onClose();
        }}
      >
        <div ref={surface} className="palette" role="dialog" aria-modal="true" aria-label={label}>
          <input
            {...noAutoCorrect}
            ref={field}
            className="palette__field"
            role="combobox"
            // A list to point at only while there is one.
            aria-expanded={count > 0}
            aria-controls={count > 0 ? listId : undefined}
            aria-autocomplete="list"
            aria-label={label}
            placeholder={placeholder}
            value={text}
            onChange={(event) => onText(event.target.value)}
            onKeyDown={onKeyDown}
          />
          {count === 0 ? (
            <p className="palette__empty">{empty}</p>
          ) : (
            <VirtualList
              // Another search is another list: read from its top, and no
              // row of the last one holds its place.
              key={search}
              items={rows}
              itemKey={rowKey}
              estimate={paletteRowHeight}
              className="palette__list"
              id={listId}
              role="listbox"
              ariaLabel={label}
              // The highlighted row is kept in view as the arrows move it,
              // the first with its section's heading over it.
              revealKey={(cursor === 0 ? rows[0] : highlighted)?.key ?? null}
              render={(row) =>
                row.kind === "section" ? (
                  <p className="palette__section">{row.title}</p>
                ) : (
                  <button
                    type="button"
                    role="option"
                    id={optionId(row.at)}
                    ref={row.at === cursor ? nameActive : undefined}
                    aria-selected={row.at === cursor}
                    aria-checked={row.item.chosen ?? false}
                    aria-disabled={row.item.busy ?? false}
                    // Where it stands in the whole list, not just the
                    // window of it on the page.
                    aria-setsize={count}
                    aria-posinset={row.at + 1}
                    // The field holds the keyboard (a combobox): rows are
                    // reached by the arrows, not by Tab.
                    tabIndex={-1}
                    className={paletteItemClassName(row.at === cursor, row.item.busy ?? false)}
                    // Keep the field focused: a click is a pick, not a blur.
                    onMouseDown={(event) => event.preventDefault()}
                    onMouseMove={() => moveTo(row.at)}
                    onClick={() => press(row.item)}
                  >
                    <span className="palette__check">{row.item.chosen && <CheckIcon />}</span>
                    {row.item.leading && <span className="palette__leading">{row.item.leading}</span>}
                    {row.item.key && <span className="palette__key">{row.item.key}</span>}
                    <span className="palette__name">{row.item.name}</span>
                    {row.item.aside && <span className="palette__aside">{row.item.aside}</span>}
                  </button>
                )
              }
            />
          )}
          <div className="palette__foot">
            <p className="palette__note" role="status">
              {note}
            </p>
            <p className="palette__keys">
              {paletteKeys(several, count).map(({ keys, does }) => (
                <span key={does}>
                  {keys.map((key) => (
                    <kbd key={key}>{key}</kbd>
                  ))}
                  {does}
                </span>
              ))}
            </p>
          </div>
        </div>
      </div>
    </ModalOverlay>
  );
}
