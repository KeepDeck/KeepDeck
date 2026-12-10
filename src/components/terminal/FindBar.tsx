import type { KeyboardEvent, MouseEvent, RefObject } from "react";
import type { FindBarView, FindOption } from "../../presentation/terminal/findBar";
import { Button } from "../../ui/Button";
import { CloseButton } from "../../ui/CloseButton";
import { ChevronDownIcon, ChevronUpIcon } from "../../ui/icons";
import { noAutoCorrect } from "../../ui/inputProps";

export interface FindBarProps {
  view: FindBarView;
  /** The field's ref: whoever focuses it and gives the pane the keyboard. */
  field: RefObject<HTMLInputElement | null>;
  onType(query: string): void;
  onToggle(option: FindOption): void;
  onStep(toward: "older" | "newer"): void;
  onClose(): void;
  onKey(event: KeyboardEvent<HTMLInputElement>): void;
  /** A press anywhere on the bar. */
  onPress(event: MouseEvent<HTMLDivElement>): void;
}

/**
 * A terminal's find bar, floating over its top right: the field with its
 * toggles, the counter, the steps to the previous and the next match, and
 * the close. Maps `view` and emits what the person does; decides nothing.
 */
export function FindBar({ view, field, onType, onToggle, onStep, onClose, onKey, onPress }: FindBarProps) {
  return (
    <div className="find-bar" role="search" onMouseDown={onPress}>
      <div className="find-bar__field">
        <input
          ref={field}
          className="find-bar__input"
          type="text"
          value={view.query}
          placeholder={view.words.placeholder}
          aria-label={view.words.field}
          onChange={(event) => onType(event.target.value)}
          onKeyDown={onKey}
          {...noAutoCorrect}
        />
        {view.toggles.map((toggle) => (
          <Button key={toggle.option} variant="ghost" size="sm" className="find-bar__toggle" title={toggle.label} pressed={toggle.pressed} onClick={() => onToggle(toggle.option)}>
            {toggle.glyph}
          </Button>
        ))}
      </div>
      {view.counter && (
        <span className={`find-bar__counter find-bar__counter--${view.counter.tone}`} role="status">
          {view.counter.text}
        </span>
      )}
      <Button variant="ghost" title={view.words.older} disabled={!view.canStep} onClick={() => onStep("older")}>
        <ChevronUpIcon />
      </Button>
      <Button variant="ghost" title={view.words.newer} disabled={!view.canStep} onClick={() => onStep("newer")}>
        <ChevronDownIcon />
      </Button>
      <CloseButton label={view.words.close} onClick={onClose} />
    </div>
  );
}
