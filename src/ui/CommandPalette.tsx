import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Button } from "@keepdeck/ui-kit";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { composes } from "@keepdeck/ui-kit/composing";
import { listStep } from "@keepdeck/ui-kit/listCursor";
import { noAutoCorrect } from "./inputProps";
import { CheckIcon } from "./icons";
import { ModalOverlay } from "./ModalOverlay";
import {
  firstCursor,
  heldAt,
  paletteItemClassName,
  paletteRowHeight,
  paletteRows,
  pressOf,
  takesPress,
  type PaletteItem,
  type PaletteRow,
  type PaletteSection,
  type Waiting,
} from "./paletteRows";
import { chordOf, paletteBindings, type Shortcut } from "../presentation/palette/shortcuts";
import { useEscape } from "./useEscape";

export type { PaletteItem, PaletteSection } from "./paletteRows";

const rowKey = (row: PaletteRow) => row.key;

interface CommandPaletteProps<Item extends PaletteItem> {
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
  /** Which list the rows are of, for a window that has several: the text may
   * stay as another comes, and the highlight starts anew. */
  list?: string;
  /** The row the highlight starts on, wherever it stands: the one left, in
   * a window come back to. The caller says it for the text it was left with. */
  startsOn?: string | null;
  /** No row is highlighted to start with: Enter takes none before the person
   * moves to one. */
  rests?: boolean;
  /** What of the rows of `text` is on its way (`takesPress`). */
  waiting: Waiting;
  /** Every row there is to offer was read. Until then the highlight has no
   * place of its own: it starts anew on the rows that come. */
  read: boolean;
  sections: readonly PaletteSection<Item>[];
  /** What it says when no row is left. */
  empty: string;
  /** What else the foot says over its keys: a refusal, a limit. */
  note: string | null;
  /** Several at once: a press adds or takes off and the window stays. Else
   * it closes on the pick, and a press on the one chosen picks nothing. */
  several: boolean;
  onPick(item: Item): void;
  /** A secondary operation offered by the selected row. */
  onMore?(item: Item): void;
  onClose(): void;
  /** For a window opened from another: the steps that led to it, and the way
   * back, which Tab takes, and Backspace in the empty field. */
  step?: { crumbs: readonly string[]; onBack(): void } | null;
  /** Drawn over the field: what else says what is picked. It leaves the
   * keyboard in the field. */
  above?: ReactNode;
  /** Decorate just the strings the virtual list draws. */
  highlightText?(value: string): ReactNode;
  /** Multi-section windows supply their tabs and local commands here. */
  modes?: {
    current: string;
    labels: readonly string[];
    select(label: string, row: Item | null): void;
    cycle(direction: 1 | -1, row: Item | null): void;
    local: readonly Shortcut[];
  };
}

/**
 * Pick out of many, the way Linear's palette does: a panel at the top of
 * the screen, a search field first, the rows under it in their sections,
 * a foot that names the keys. The arrows walk every section as one list,
 * Enter or a click presses a row (`pressOf`); Escape or a press outside
 * closes it. One for every kind of pick — what is offered, in which
 * sections, and what a text leaves of it is the caller's.
 */
export function CommandPalette<Item extends PaletteItem>({ label, placeholder, text, onText, search, list = "", startsOn = null, rests = false, waiting, read, sections, empty, note, several, onPick, onMore, onClose, step = null, above, modes, highlightText = (value) => value }: CommandPaletteProps<Item>) {
  const surface = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  /** The rows of this search in this list. */
  const of = `${list}\n${search}`;
  /** The row the highlight is on, and of which rows it is: none yet for
   * others, until there is a row to start on. */
  const [highlight, setHighlight] = useState<{ of: string; value: string } | null>(null);
  const moveTo = (item: PaletteItem) => setHighlight({ of, value: item.value });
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
  useEscape(modes && step ? step.onBack : onClose, true, surface);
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
  const wanted = highlight?.of === of ? highlight.value : startsOn;
  const held = heldAt(rows, wanted);
  // A disappearing target must not turn Enter into a write to its neighbour.
  const lost = modes && wanted !== null && held === null;
  const itemAt = (at: number) => rows.find((row) => row.kind === "item" && row.at === at);
  const first = rests || lost ? -1 : firstCursor(sections, several, search);
  // Held from the first rows read on: a mark that comes later moves no
  // highlight.
  const start = held === null && read ? itemAt(first) : undefined;
  if (start?.kind === "item") moveTo(start.item);
  // A pending page can be discarded before it ever gets a highlight.
  // Returning to the previous list must still honour its new starting position.
  else if (highlight && highlight.of !== of) setHighlight(null);
  const cursor = held ?? first;
  const optionId = (index: number) => `${listId}-option-${index}`;
  const highlighted = itemAt(cursor);
  const current = highlighted?.kind === "item" ? highlighted.item : null;
  const more = (modes || !step) && current?.moreDoes && onMore && !current.busy && !current.refusal && takesPress(current, waiting, held !== null) ? current : null;

  const press = (item: Item, pointed: boolean) => {
    if (!takesPress(item, waiting, pointed)) return;
    const { closes, picks } = pressOf(item, several);
    // Closed first: what the pick opens in its place must stay open.
    if (closes) onClose();
    if (picks) onPick(item);
    // The text stays, and the next word replaces it.
    if (!closes) field.current?.select();
  };
  const move = (key: "ArrowUp" | "ArrowDown") => {
    const to = itemAt(listStep(key, cursor, count) ?? 0);
    if (to?.kind === "item") moveTo(to.item);
  };
  const { bindings, hints } = paletteBindings({
    previous: () => move("ArrowUp"),
    next: () => move("ArrowDown"),
    pick: current && !current.busy && !current.refusal && takesPress(current, waiting, held !== null) ? () => press(current, true) : undefined,
    close: onClose,
    back: step?.onBack,
    more: more?.moreDoes ? {
      label: more.moreDoes,
      run: () => onMore?.(more),
    } : undefined,
    cycle: modes && ((direction) => modes.cycle(direction, current)),
    local: modes?.local,
  }, count, several, text === "");
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.defaultPrevented || composes(event.nativeEvent)) return;
    const binding = bindings.get(chordOf(event));
    if (!binding) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat || binding.repeat) binding.run();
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
          {(above || modes) && (
            <div className="palette__above">
              {modes && <div className="form__types form__types--sm" role="group" aria-label="Palette mode" onMouseDown={(e) => e.preventDefault()}>
                {modes.labels.map((label) => (
                  <Button size="sm" key={label} pressed={modes.current === label}
                    onClick={() => modes.select(label, current)}>{label}</Button>
                ))}
              </div>}
              {above}
            </div>
          )}
          <div className="palette__head">
            {step?.crumbs.map((crumb) => (
              <span key={crumb} className="palette__crumb">
                {crumb}
              </span>
            ))}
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
          </div>
          {count === 0 ? (
            <p className="palette__empty">{empty}</p>
          ) : (
            <VirtualList
              // Another search, or list, is another one here: read from its top, and no
              // row of the last one holds its place.
              key={of}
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
                    aria-disabled={(row.item.busy ?? false) || row.item.refusal !== undefined}
                    // Where it stands in the whole list, not just the
                    // window of it on the page.
                    aria-setsize={count}
                    aria-posinset={row.at + 1}
                    // The field holds the keyboard (a combobox): rows are
                    // reached by the arrows, not by Tab.
                    tabIndex={-1}
                    className={paletteItemClassName(row.at === cursor, row.item)}
                    // Keep the field focused: a click is a pick, not a blur.
                    onMouseDown={(event) => event.preventDefault()}
                    onMouseMove={() => moveTo(row.item)}
                    onClick={() => press(row.item, true)}
                  >
                    <span className="palette__check">{row.item.chosen && <CheckIcon />}</span>
                    {row.item.leading && <span className="palette__leading">{row.item.leading}</span>}
                    {row.item.key && <span className="palette__key">{highlightText(row.item.key)}</span>}
                    <span className="palette__name">
                      {row.item.shown ?? highlightText(row.item.name)}
                      {row.item.under && <span className="palette__under kd-one-line">{row.item.under}</span>}
                      {row.item.refusal !== undefined && <span className="palette__refusal">{row.item.refusal}</span>}
                    </span>
                    {row.item.gauge}
                    {row.item.aside && <span className="palette__aside">{highlightText(row.item.aside)}</span>}
                  </button>
                )
              }
            />
          )}
          <div className="palette__foot">
            <p className="palette__note" role="status">
              {note}
            </p>
            <div className="palette__keys">
              {hints.map(({ keys, does, run }) => (
                <button key={keys.join("+")} className="palette__shortcut" data-icon-only={!does || undefined} type="button" tabIndex={-1}
                  onMouseDown={(e) => e.preventDefault()} onClick={run}>
                  {keys.map((key) => <kbd key={key}>{key}</kbd>)}
                  {does}
                </button>
              ))}
            </div>
          </div>
        </div>
      </div>
    </ModalOverlay>
  );
}
