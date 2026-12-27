import { noAutoCorrect } from "@keepdeck/ui-kit/inputProps";
import type { RunSnapshot } from "../runView";

type Draft = NonNullable<RunSnapshot["draft"]>;

interface RunCommandFormProps {
  draft: Draft;
  change(draft: Draft): void;
  autoFocus: boolean;
  ready: boolean;
  save(name: string, command: string): void;
  cancel(): void;
}

export function RunCommandForm({ draft, change, autoFocus, ready, save, cancel }: RunCommandFormProps) {
  const { command, name } = draft;
  function submit() {
    if (ready && command.trim()) save(name, command);
  }

  return (
    <div className="run__form">
      <textarea
        {...noAutoCorrect}
        className="form__input run__command"
        value={command}
        rows={3}
        autoFocus={autoFocus}
        onChange={(event) => change({ ...draft, command: event.target.value })}
        onKeyDown={(event) => {
          if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
            event.preventDefault();
            submit();
          }
        }}
        placeholder="e.g. pnpm dev — $KEEPDECK_PORT is yours to use"
        aria-label="Command to run"
      />
      <input
        {...noAutoCorrect}
        className="form__input run__save-name"
        value={name}
        onChange={(event) => change({ ...draft, name: event.target.value })}
        placeholder="Name (optional)"
        aria-label="Preset name"
      />
      <div className="run__launch">
        <button type="button" className="form__cancel run__go" onClick={cancel}>Cancel</button>
        <button
          type="button"
          className="form__create run__go"
          disabled={!ready || !command.trim()}
          onClick={submit}
          title={command.trim() ? "Save the command" : "Type a command first"}
        >
          {draft.presetId !== null ? "Save" : "Add"}
        </button>
      </div>
    </div>
  );
}
