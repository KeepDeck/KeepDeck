import { useState } from "react";
import { noAutoCorrect } from "@keepdeck/ui-kit/inputProps";
import type { RunPreset } from "../domain";

interface RunCommandFormProps {
  preset?: RunPreset;
  save(name: string, command: string): void;
  cancel(): void;
}

export function RunCommandForm({ preset, save, cancel }: RunCommandFormProps) {
  const [command, setCommand] = useState(preset?.command ?? "");
  const [name, setName] = useState(preset?.name ?? "");
  function submit() {
    if (command.trim()) save(name, command);
  }

  return (
    <div className="run__form">
      <textarea
        {...noAutoCorrect}
        className="form__input run__command"
        value={command}
        rows={3}
        autoFocus
        onChange={(event) => setCommand(event.target.value)}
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
        onChange={(event) => setName(event.target.value)}
        placeholder="Name (optional)"
        aria-label="Preset name"
      />
      <div className="run__launch">
        <button type="button" className="form__cancel run__go" onClick={cancel}>Cancel</button>
        <button
          type="button"
          className="form__create run__go"
          disabled={!command.trim()}
          onClick={submit}
          title={command.trim() ? "Save the command" : "Type a command first"}
        >
          {preset ? "Save" : "Add"}
        </button>
      </div>
    </div>
  );
}
