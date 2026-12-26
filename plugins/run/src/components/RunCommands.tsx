import { useState } from "react";
import type { WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { CloseIcon, EditIcon } from "@keepdeck/ui-kit/icons";
import { shortPath } from "@keepdeck/ui-kit/paths";
import {
  addPreset, commandRows, removePreset, updatePreset,
  type RunPreset, type RunSession,
} from "../domain";
import { useRunRuntime } from "../runtime";
import { RunCommandForm } from "./RunCommandForm";
import { RunCommandRow } from "./RunCommandRow";

interface RunCommandsProps {
  workspace: WorkspaceSnapshot;
  target: string;
  presets: RunPreset[];
  savePresets(next: RunPreset[]): void;
  sessions: RunSession[];
  shownId?: string;
  pick(id: string): void;
}

export function RunCommands({ workspace, target, presets, savePresets, sessions, shownId, pick }: RunCommandsProps) {
  const { manager } = useRunRuntime();
  const [draft, setDraft] = useState<RunPreset | "new" | null>(null);
  const rows = commandRows(presets, sessions, target);

  function save(name: string, command: string) {
    if (!draft) return;
    if (draft === "new") {
      // A deleted preset's id can still belong to a live command.
      const reserved = sessions.flatMap((session) => session.presetId ? [session.presetId] : []);
      savePresets(addPreset(presets, name, command, reserved));
    } else {
      savePresets(updatePreset(presets, draft.id, name, command));
    }
    setDraft(null);
  }

  function remove(preset: RunPreset) {
    savePresets(removePreset(presets, preset.id));
    manager.removeDeadRunsFor(workspace, preset.id);
    if (draft && draft !== "new" && draft.id === preset.id) setDraft(null);
  }

  function launch(preset: RunPreset, elsewhere?: RunSession) {
    const worktree = elsewhere?.worktree ?? target;
    const branch = elsewhere ? elsewhere.branch : workspace.panes.find((pane) => pane.cwd === target)?.branch;
    void manager.launchRun(
      workspace,
      { worktree, ...(branch && { branch }) },
      { presetId: preset.id, name: preset.name, command: preset.command },
    ).then(pick);
  }

  return (
    <>
      <div className="run__sect">
        <span className="form__label">Commands</span>
        <button
          type="button"
          className="run__sect-add"
          onClick={() => setDraft(draft ? null : "new")}
          title="Add command"
          aria-label="Add command"
          aria-expanded={draft !== null}
        >
          +
        </button>
      </div>
      {draft && (
        <RunCommandForm
          key={draft === "new" ? "new" : draft.id}
          preset={draft === "new" ? undefined : draft}
          save={save}
          cancel={() => setDraft(null)}
        />
      )}
      {!rows.length && !draft && (
        <div className="run__empty">
          <span className="run__empty-title">No run commands yet</span>
          <span className="run__empty-sub">
            Add one to launch the app you're building — <code>$KEEPDECK_PORT</code>, the worktree and its branch come preset.
          </span>
        </div>
      )}
      <ul className="run__cmds">
        {rows.map(({ preset, session, elsewhere }) => {
          const name = preset ? preset.name : session.name;
          return (
            <li key={preset ? `p:${preset.id}` : `s:${session.id}`} className="run__item">
              <RunCommandRow
                session={session}
                name={name}
                title={preset ? preset.command : session.command}
                shownId={shownId}
                pick={pick}
                run={preset ? () => launch(preset) : () => void manager.restartRun(session.id)}
              >
                {preset ? (
                  <>
                    <button type="button" className="run__act" title={`Edit "${name}"`}
                      aria-label={`Edit preset ${name}`} onClick={() => setDraft(preset)}>
                      <EditIcon />
                    </button>
                    <button type="button" className="run__act" title={`Delete "${name}"`}
                      aria-label={`Delete preset ${name}`} onClick={() => remove(preset)}>
                      <CloseIcon />
                    </button>
                  </>
                ) : <RemoveRun session={session} label={name} />}
              </RunCommandRow>
              {elsewhere.map((other) => {
                const label = other.worktree === workspace.cwd ? "workspace folder" : other.branch ?? shortPath(other.worktree);
                return (
                  <RunCommandRow
                    key={other.id}
                    session={other}
                    name={name}
                    location={label}
                    title={other.worktree}
                    shownId={shownId}
                    pick={pick}
                    run={() => preset ? launch(preset, other) : void manager.restartRun(other.id)}
                  >
                    <RemoveRun session={other} label={`${name} in ${label}`} />
                  </RunCommandRow>
                );
              })}
            </li>
          );
        })}
      </ul>
    </>
  );
}

function RemoveRun({ session, label }: { session: RunSession; label: string }) {
  const { manager } = useRunRuntime();
  return (
    <button type="button" className="run__act" title="Remove (kills the process if it still runs)"
      aria-label={`Remove run ${label}`} onClick={() => manager.removeRun(session.id)}>
      <CloseIcon />
    </button>
  );
}
