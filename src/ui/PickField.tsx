import { useId } from "react";
import { ChevronDownIcon } from "./icons";

interface PickFieldProps {
  /** What is picked here, as a noun ("Parent"): the button is named by it and
   * its value, "Parent: task-6 · Ship the docs". */
  name: string;
  /** What is picked, in words. */
  value: string;
  /** `field`: a form's field. `inline`: a value in a line of text. The two
   * a `Dropdown` has, so a field that opens a window stands beside one that
   * opens a menu as its like. */
  look: "field" | "inline";
  onOpen(): void;
}

/** A field whose value is picked in a window of its own (the palette): the
 * button that shows it and opens the window. */
export function PickField({ name, value, look, onOpen }: PickFieldProps) {
  const id = useId();
  return (
    <div className={`dropdown ${look === "field" ? "dropdown--sm" : "dropdown--inline"}`}>
      <span id={`${id}-name`} hidden>
        {name}:
      </span>
      <button
        type="button"
        className="form__input dropdown__button"
        aria-haspopup="dialog"
        aria-labelledby={`${id}-name ${id}-value`}
        onClick={(event) => {
          // WebKit gives a pressed button no focus, and the window hands it
          // back to what had it: this field, as after a Dropdown's pick.
          event.currentTarget.focus();
          onOpen();
        }}
      >
        <span id={`${id}-value`} className="dropdown__label" title={value}>
          {value}
        </span>
        <ChevronDownIcon />
      </button>
    </div>
  );
}
