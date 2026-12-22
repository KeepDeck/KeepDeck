import { useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { FloatingListbox } from "./FloatingListbox";
import { ChevronDownIcon } from "./icons";
import { listStep, typeAhead, type Typed } from "./listCursor";
import { useAwayClose } from "./useAwayClose";
import { dropdownView, pickerKeyOf, type DropdownOption } from "./dropdownView";

export type { DropdownOption } from "./dropdownView";

interface DropdownProps {
  options: DropdownOption[];
  value: string;
  onChange(value: string): void;
  /** What is picked here, as a noun ("Status"): the control is named by it
   *  and its value, "Status: Review". */
  ariaLabel: string;
  /** Extra class on the wrapper (layout belongs to the call site). */
  className?: string;
  /** `field` (default): a form field the width of its column. `inline`: a
   *  value in a line of text — a property list's "To do ▾" — as wide as
   *  its words, its menu as wide as its options rather than as the narrow
   *  value that opened it. */
  variant?: "field" | "inline";
  /** `md` (default): a dialog's field. `sm`: a toolbar's or a compact
   *  form's — a button's height, as wide as its value, its menu as wide as
   *  its options (never narrower than the field). */
  size?: "md" | "sm";
  /** An offer rather than a value ("Attach an artifact…"): quieter ink,
   *  small type — it says what can be done, not what is. */
  quiet?: boolean;
  /** Words under the options, inside the menu — why an option is
   *  disabled, said where the person meets it. */
  note?: ReactNode;
  /** How high the menu may grow, in px (`FloatingListbox`): a menu read
   *  whole, its note with it, names `Infinity`. */
  maxHeight?: number;
  /** The whole control idles: it keeps its value on show and opens
   *  nothing — where the choice stands but does not apply here. */
  disabled?: boolean;
}

/**
 * An in-app replacement for `<select>`: the app renders its own UI for every
 * interaction (no system dialogs, no WebView context menus), and a native
 * select popup is the same kind of foreign chrome. The closed control is a
 * form field; the open menu is our DOM portaled into a viewport-level floating
 * layer, so panel overflow cannot clip it. It closes on pick, click-outside,
 * Escape and Tab.
 *
 * Open, the focus is IN the list, on the picked option — by the mouse too:
 * WebKit gives a pressed button no focus, and a key would otherwise go to
 * whatever stands around the control, an Escape to the dialog.
 */
export function Dropdown({
  options,
  value,
  onChange,
  ariaLabel,
  className,
  variant = "field",
  size = "md",
  quiet = false,
  note,
  maxHeight,
  disabled = false,
}: DropdownProps) {
  const [open, setOpen] = useState(false);
  // An idle control drops the menu it had open — enabled again, it must
  // not spring back open on its own.
  if (disabled && open) setOpen(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const menuRef = useRef<HTMLUListElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const listId = useId();

  useAwayClose(open, () => setOpen(false), rootRef, menuRef);
  const view = dropdownView({ options, value, open, variant, size, quiet, disabled, className });
  const { menuOpen } = view;

  /** The menu goes by the person's own doing: the option holding the focus
   * is unmounted with it, and the focus would fall to <body>. */
  const letGo = (withKey: boolean) => {
    buttonRef.current?.focus({ ...(withKey ? BY_KEY : {}), preventScroll: true });
    setOpen(false);
  };
  const typed = useRef<Typed | null>(null);
  const openedByKey = useRef(false);
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    const does = pickerKeyOf(e, menuOpen);
    if (does === "pass") return;
    // Local, not a window listener: the keys are the dropdown's only while
    // focus is inside it, so modal layers keep their own.
    e.stopPropagation();
    if (does === "press") return;
    if (does === "seek") {
      const items = optionsOf(menuRef.current);
      const at = items.findIndex((item) => item === document.activeElement);
      const step = listStep(e.key, at, items.length);
      const found = step === null ? typeAhead(items.map((item) => item.textContent ?? ""), at, typed.current, e, Date.now()) : null;
      if (found) typed.current = found.typed;
      if (step === null && found === null) return;
      const to = step ?? found?.to ?? null;
      if (to !== null) items[to].focus(BY_KEY);
    }
    e.preventDefault();
    if (does === "close") letGo(true);
  };

  return (
    <div
      ref={rootRef}
      className={view.className}
      onKeyDown={onKeyDown}
    >
      <span id={`${listId}-name`} hidden>
        {ariaLabel}:
      </span>
      <button
        ref={buttonRef}
        type="button"
        className="form__input dropdown__button"
        aria-haspopup="listbox"
        aria-expanded={menuOpen}
        aria-controls={menuOpen ? listId : undefined}
        // Named by what it picks AND what is picked: an `aria-label` alone
        // would stand in place of the value the control shows. By reference,
        // as a value may be a composition, not only text.
        aria-labelledby={`${listId}-name ${listId}-value`}
        disabled={disabled}
        onClick={(e) => {
          openedByKey.current = byKey(e);
          setOpen((o) => !o);
        }}
      >
        <span id={`${listId}-value`} className="dropdown__label">{view.current}</span>
        <ChevronDownIcon />
      </button>
      {menuOpen && (
        <FloatingListbox
          anchorRef={rootRef}
          listRef={menuRef}
          id={listId}
          aria-label={ariaLabel}
          widthFrom={view.widthFrom}
          maxHeight={maxHeight}
          onAnchorHidden={() => letGo(false)}
          onShown={() => {
            typed.current = null;
            const items = optionsOf(menuRef.current);
            (items.find((item) => item.getAttribute("aria-selected") === "true") ?? items[0])?.focus(openedByKey.current ? BY_KEY : undefined);
          }}
          // A press inside the list takes the focus nowhere — onto the
          // dialog around it, where Escape is the dialog's. On the list
          // itself it is its scrollbar's, and the list takes the focus.
          tabIndex={-1}
          onMouseDown={(e) => {
            if (e.target !== e.currentTarget) e.preventDefault();
          }}
        >
          {view.items.map((o) => (
            <li key={o.value}>
              <button
                type="button"
                role="option"
                aria-selected={o.selected}
                // Refused, yet reachable: a keyboard or a reader still meets
                // it, and hears why (the note) — `disabled` would drop it from
                // both. A press picks nothing.
                aria-disabled={o.disabled || undefined}
                aria-describedby={o.disabled && note ? `${listId}-note` : undefined}
                className={o.className}
                onClick={(e) => {
                  if (o.disabled) return;
                  onChange(o.value);
                  letGo(byKey(e));
                }}
              >
                {o.label}
              </button>
            </li>
          ))}
          {note && (
            <li role="none" id={`${listId}-note`} className="dropdown__note">
              {note}
            </li>
          )}
        </FloatingListbox>
      )}
    </div>
  );
}

/** Whether a click is Enter's or Space's: one of no mouse presses. */
const byKey = (click: { detail: number }) => click.detail === 0;

/** A focus a key moved shows where it is: after a press of the mouse WebKit
 * draws no ring on what a script focuses, whatever moved it there. */
const BY_KEY: FocusOptions & { focusVisible: boolean } = { focusVisible: true };

/** A picker's options as drawn, in order: what is typed is looked up in
 * their words, as a label may be a composition. */
function optionsOf(list: HTMLElement | null): HTMLButtonElement[] {
  return list ? Array.from(list.querySelectorAll<HTMLButtonElement>('[role="option"]')) : [];
}
