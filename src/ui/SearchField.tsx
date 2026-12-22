import type { KeyboardEvent } from "react";
import { composes } from "@keepdeck/ui-kit/composing";
import { noAutoCorrect } from "./inputProps";

interface SearchFieldProps {
  value: string;
  onChange(value: string): void;
  /** Escape in the empty field: the keyboard is let go. */
  onLeave(): void;
  /** What it searches: its name, and its words while it is empty. */
  label: string;
  title?: string;
  className?: string;
}

/** A field that searches what is on screen. Escape is its own: it clears the
 * text, then leaves the field; the window around it hears neither. */
export function SearchField({ value, onChange, onLeave, label, title, className }: SearchFieldProps) {
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // An input method's Escape drops what is being composed.
    if (event.key !== "Escape" || composes(event.nativeEvent)) return;
    event.preventDefault();
    event.stopPropagation();
    if (value !== "") return onChange("");
    event.currentTarget.blur();
    onLeave();
  };
  return (
    <input
      {...noAutoCorrect}
      type="search"
      className={["form__input", className].filter(Boolean).join(" ")}
      dir="auto"
      placeholder={label}
      aria-label={label}
      title={title}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      onKeyDown={onKeyDown}
    />
  );
}
