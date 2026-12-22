/**
 * A button that opens a short list of ACTIONS.
 *
 * Not `Dropdown`, which is this app's replacement for `<select>`: that one
 * carries a value, marks one option selected, and reports itself to a screen
 * reader as a listbox. A menu has no value and nothing is selected in it —
 * every item is a thing that happens when pressed. Reusing the listbox for
 * actions would tell a screen-reader user they are choosing among states.
 *
 * It shows three dots: what more can be done with the thing beside it, or
 * what did not fit in a bar. Its name says which. Where what did not fit is
 * counted, it shows the count (`+2`) instead.
 *
 * Positioning, portalling and clipping are `FloatingListbox`'s, and going-away
 * is `useAwayClose`'s — the same one `Dropdown` uses, so a menu and a select
 * cannot drift apart in how they let go. What a key does is one rule for both
 * too (`pickerKeyOf`), and stays local to each: open, the menu keeps every
 * plain key, and a dialog above keeps its own Escape.
 */
import { useId, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { Button, type ButtonSize, type ButtonVariant } from "./Button";
import { pickerKeyOf } from "./dropdownView";
import { FloatingListbox } from "./FloatingListbox";
import { BY_KEY, type FocusHow } from "./focusShown";
import { listStep } from "./listCursor";
import { useAwayClose } from "./useAwayClose";

export interface MenuAction {
  id: string;
  label: ReactNode;
  onSelect(): void;
  disabled?: boolean;
  /** Why it is refused, when it is. A disabled item with no reason leaves the
   *  reader guessing at a rule they cannot see — so this is DRAWN, under the
   *  label, rather than hidden in a `title` this platform never renders.
   *
   *  Only refusals get a second line. An enabled item explaining itself is a
   *  different feature (a menu of descriptions), and the two would be told
   *  apart by nothing the reader can see. */
  refusal?: string;
  /** A rule above this item — where one group of acts ends and the next
   *  begins. Never above the first item. */
  separatorBefore?: boolean;
}

export interface MenuButtonProps {
  actions: readonly MenuAction[];
  /** Names both the button and the menu it opens. */
  ariaLabel: string;
  title?: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  className?: string;
  /** The button is no Tab stop: it lies under something. */
  untabbed?: boolean;
  /** What the button shows in place of the three dots. */
  children?: ReactNode;
}

export function MenuButton({
  actions,
  ariaLabel,
  title,
  variant,
  size,
  className,
  untabbed,
  children = "⋯",
}: MenuButtonProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const menuRef = useRef<HTMLUListElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuId = useId();

  // Closing unmounts whatever was focused in the menu, and focus lands on
  // `<body>` — from where the next Tab restarts at the top of the page. So
  // when the menu goes away by the user's own doing (a pick, an Escape),
  // focus goes back where it started.
  //
  // Not on pointer-away: there the browser is already giving focus to whatever
  // was pressed, and taking it back would be the menu having the last word
  // over the thing the user actually reached for.
  const closeAndRestore = (how?: FocusHow) => {
    triggerRef.current?.focus(how);
    setOpen(false);
  };

  // An empty action set has no menu to show, and saying otherwise would leave
  // `aria-expanded` claiming a layer that is not rendered.
  const menuOpen = open && actions.length > 0;

  useAwayClose(open, () => setOpen(false), rootRef, menuRef);

  return (
    <div
      ref={rootRef}
      className={`kd-menu${className ? ` ${className}` : ""}`}
      // The trigger's keys: the open list keeps its own (`MenuList`).
      onKeyDown={(event) => onMenuKey(event, menuOpen, menuRef.current, closeAndRestore)}
    >
      <Button
        ref={triggerRef}
        variant={variant}
        size={size}
        label={ariaLabel}
        title={title}
        hasPopup="menu"
        untabbed={untabbed}
        expanded={menuOpen}
        controls={menuOpen ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
      >
        {children}
      </Button>
      {menuOpen && (
        <MenuList
          anchorRef={rootRef}
          listRef={menuRef}
          id={menuId}
          ariaLabel={ariaLabel}
          actions={actions}
          onClose={closeAndRestore}
          onAnchorHidden={() => setOpen(false)}
        />
      )}
    </div>
  );
}

/**
 * The list a menu opens — its items, how the keyboard walks them, how a
 * pick lets go — whatever opened it: a button (`MenuButton`) or a pointer
 * (`ContextMenu`). One list, so the two kinds of menu cannot drift apart in
 * how they read or how they are walked.
 */
export function MenuList({
  anchorRef,
  listRef,
  id,
  ariaLabel,
  actions,
  onClose,
  onAnchorHidden,
}: {
  anchorRef: RefObject<HTMLElement | null>;
  listRef: RefObject<HTMLUListElement | null>;
  id: string;
  ariaLabel: string;
  actions: readonly MenuAction[];
  /** Let go by the user's own doing — a pick, an Escape: the opener puts
   *  focus back where it started, shown when a key let go (`how`). */
  onClose(how?: FocusHow): void;
  onAnchorHidden?: () => void;
}) {
  // A menu is walked by the keyboard: opened, focus is on its first item —
  // once it is drawn, as a hidden list takes no focus and the keys would
  // stay where the menu was opened from; the arrows (and Home / End) move
  // it along, wrapping — the menu pattern its role announces.
  return (
    <FloatingListbox
      anchorRef={anchorRef}
      listRef={listRef}
      id={id}
      role="menu"
      widthFrom="content"
      // A menu is read whole — every act, and the reason one is refused —
      // so only the viewport bounds it, never the cap a list of states
      // scrolls under.
      maxHeight={Infinity}
      aria-label={ariaLabel}
      onAnchorHidden={onAnchorHidden}
      onShown={() => itemsOf(listRef.current)[0]?.focus()}
      // A press on its scrollbar or on a refused item leaves the focus in
      // the menu: WebKit gives a pressed button none, and an Escape would
      // be the dialog's around it.
      tabIndex={-1}
      onKeyDown={(event) => onMenuKey(event, true, listRef.current, onClose)}
    >
      {actions.map((action, at) => (
        <MenuItem key={action.id} action={action} separated={at > 0 && action.separatorBefore === true} onClose={onClose} />
      ))}
    </FloatingListbox>
  );
}

function MenuItem({ action, separated, onClose }: { action: MenuAction; separated: boolean; onClose(): void }) {
  return (
    <>
      {separated && <li role="separator" className="kd-menu__separator" />}
      <li role="none">
        <button
          type="button"
          role="menuitem"
          className="kd-menu__item"
          /* `aria-disabled`, not `disabled`: a refused item has to stay
             reachable, or the reason it carries is unreadable to exactly
             the person it is for. A native disabled button takes no
             pointer, no hover and no focus — it can only be looked at,
             which is why its explanation used to live in a `title` and
             go nowhere. */
          aria-disabled={action.disabled || undefined}
          onClick={() => {
            if (action.disabled) return;
            // Focus first, then act: whatever the action opens is free
            // to take focus for itself, and nothing follows behind it
            // to pull focus back out.
            onClose();
            action.onSelect();
          }}
        >
          <span className="kd-menu__label">{action.label}</span>
          {action.disabled && action.refusal && <span className="kd-menu__refusal">{action.refusal}</span>}
        </button>
      </li>
    </>
  );
}

/** Carries out what a key does to a menu, by the pickers' own rule
 * (`pickerKeyOf`). Local, not a window listener: the keys are the menu's
 * only while focus is on it, so modal layers keep their own. */
function onMenuKey(event: KeyboardEvent<HTMLElement>, open: boolean, menu: HTMLElement | null, close: (how: FocusHow) => void): void {
  const does = pickerKeyOf(event, open);
  if (does === "pass") return;
  event.stopPropagation();
  if (does === "press") return;
  if (does === "seek") {
    const items = itemsOf(menu);
    const to = listStep(event.key, items.findIndex((item) => item === document.activeElement), items.length);
    if (to === null) return;
    items[to].focus(BY_KEY);
  }
  event.preventDefault();
  if (does === "close") close(BY_KEY);
}

/** A menu's items, in order. */
function itemsOf(menu: HTMLElement | null): HTMLButtonElement[] {
  return menu ? Array.from(menu.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')) : [];
}
