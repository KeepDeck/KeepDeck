import type { ReactNode } from "react";

/** One option of a Dropdown: the value it sends, what it renders, and
 * whether it is refused now. */
export interface DropdownOption {
  value: string;
  /** What the option (and the closed control, when picked) renders — plain
   * text for most call sites, or a small composition (a name plus a status
   * icon) when text alone can't carry it. */
  label: ReactNode;
  /** What the closed control shows while this option is picked, when its
   * menu row carries more than the control should (a figure, a bar beside
   * the name); its label otherwise. */
  current?: ReactNode;
  /** Shown but not to be picked — where a choice exists and is refused
   * now; a note of the menu (`DropdownNote`) says why. */
  disabled?: boolean;
}

/** What is said under the options: why those of `of` are refused now, or, of
 * none, what the choice itself is. */
export interface DropdownNote {
  of: readonly string[];
  words: ReactNode;
}

/** What the Dropdown draws for what it is given — every decision of the
 * control, away from React: the component holds the open state, the refs
 * and the focus, and maps this. */
export interface DropdownView {
  className: string;
  /** Whether the menu is drawn: open, enabled, and something to pick — a
   * listbox with no options is a dead layer to a pointer and a lie to a
   * screen reader, and the aria pair reports this same answer. */
  menuOpen: boolean;
  /** The closed control's words: the picked option's, or the raw value. */
  current: ReactNode;
  /** How wide the menu is: the anchor's (a field as wide as its form), or
   * its content's, never narrower than the anchor — wherever the control is
   * only as wide as its picked value (a value inside a line of text, a
   * small field in a toolbar), which a longer option would outgrow. */
  widthFrom: "anchor" | "content";
  items: { value: string; label: ReactNode; disabled: boolean; selected: boolean; className: string }[];
}

export function dropdownView(input: {
  options: readonly DropdownOption[];
  value: string;
  open: boolean;
  variant: "field" | "inline";
  size: "md" | "sm";
  quiet: boolean;
  /** The whole control is idle: it keeps showing its value, opens nothing. */
  disabled?: boolean;
  className?: string;
}): DropdownView {
  const { options, value } = input;
  const picked = options.find((option) => option.value === value);
  const items = options.map((option) => {
    const selected = option.value === value;
    return {
      value: option.value,
      label: option.label,
      disabled: option.disabled === true,
      selected,
      className: selected ? "dropdown__option dropdown__option--active" : "dropdown__option",
    };
  });
  return {
    className: [
      "dropdown",
      input.variant === "inline" && "dropdown--inline",
      input.size === "sm" && "dropdown--sm",
      input.quiet && "dropdown--quiet",
      input.className,
    ]
      .filter(Boolean)
      .join(" "),
    menuOpen: input.open && input.disabled !== true && options.length > 0,
    current: picked === undefined ? value : (picked.current ?? picked.label),
    widthFrom: input.variant === "inline" || input.size === "sm" ? "content" : "anchor",
    items,
  };
}

/** What a key press does to a picker or a menu: nothing of its own (`pass`: it is
 * the page's), let the menu go (`close`), press what has the focus
 * (`press`), look for an item (`seek`), or nothing at all (`drop`). */
export type PickerKey = "pass" | "close" | "press" | "seek" | "drop";

/** What a key does. Open, every plain key is the menu's, used or not: a
 * letter must not reach a shortcut of the page under it, nor Escape a
 * modal. A chord is always the page's. The repeat of a held Enter picks
 * nothing and opens nothing: the press that opened the menu is not the one
 * that picks in it, nor the one that picked the one to open it again. */
export function pickerKeyOf(
  key: { key: string; repeat: boolean; metaKey: boolean; ctrlKey: boolean; altKey: boolean },
  menuOpen: boolean,
): PickerKey {
  if (key.metaKey || key.ctrlKey || key.altKey) return "pass";
  if (key.key === "Enter" && key.repeat) return "drop";
  if (!menuOpen) return "pass";
  switch (key.key) {
    case "Escape":
    case "Tab":
      return "close";
    case "Enter":
    case " ":
      return "press";
    default:
      return "seek";
  }
}
