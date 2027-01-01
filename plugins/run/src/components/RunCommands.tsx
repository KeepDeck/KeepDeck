import { useState } from "react";
import type { WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { CloseIcon, EditIcon } from "@keepdeck/ui-kit/icons";
import { shortPath } from "@keepdeck/ui-kit/paths";
import {
  addPreset, commandRows, removePreset, updatePreset,
  type RunPreset, type RunSession,
} from "../domain";
import type { RunModel, RunSnapshot } from "../runView";
import { useRunRuntime } from "../runtime";
import { RunCommandForm } from "./RunCommandForm";
import { RunCommandRow } from "./RunCommandRow";

interface RunCommandsProps {
  workspace: WorkspaceSnapshot;
  target: NonNullable<RunSnapshot["target"]>;
  attached(session: RunSession): boolean;
  presets: RunPreset[];
  savePresets(next: RunPreset[]): void;
  sessions: RunSession[];
  shownId?: string;
  model: RunModel;
  draft: RunSnapshot["draft"];
  ready: boolean;
}

export function RunCommands({ workspace, target, attached, presets, savePresets, sessions, shownId, model, draft, ready }: RunCommandsProps) {
  const { manager } = useRunRuntime();
  const { setDraft, pick } = model;
  const [focusDraft, setFocusDraft] = useState(false);
  // Until presets arrive we cannot tell an orphan from a saved command.
  const rows = ready ? commandRows(presets, sessions, target.cwd) : [];

  function openDraft(preset?: RunPreset) {
    setFocusDraft(true);
    setDraft({ presetId: preset?.id ?? null, name: preset?.name ?? "", command: preset?.command ?? "" });
  }

  function save(name: string, command: string) {
    if (!ready || !draft) return;
    if (draft.presetId === null) {
      // A deleted preset's id can still belong to a live command.
      const reserved = sessions.flatMap((session) => session.presetId ? [session.presetId] : []);
      savePresets(addPreset(presets, name, command, reserved));
    } else {
      savePresets(updatePreset(presets, draft.presetId, name, command));
    }
    setDraft(null);
  }

  function remove(preset: RunPreset) {
    savePresets(removePreset(presets, preset.id));
    manager.removeDeadRunsFor(workspace, preset.id);
    if (draft?.presetId === preset.id) setDraft(null);
  }

  function launch(preset: RunPreset, elsewhere?: RunSession) {
    const { worktree, place, branch } = elsewhere ?? {
      worktree: target.cwd, place: target.value,
      branch: workspace.panes.find((pane) => pane.cwd === target.cwd)?.branch ?? target.branch,
    };
    void manager.launchRun(
      workspace,
      { worktree, place, ...(branch && { branch }) },
      { presetId: preset.id, name: preset.name, command: preset.command },
    ).then(model.afterLaunch());
  }

  return (
    <>
      <div className="run__sect">
        <span className="form__label">Commands</span>
        <button
          type="button"
          className="run__sect-add"
          onClick={() => draft ? setDraft(null) : openDraft()}
          title="Add command"
          aria-label="Add command"
          aria-expanded={draft !== null}
        >
          +
        </button>
      </div>
      {draft && (
        <RunCommandForm
          key={draft.presetId ?? "new"}
          draft={draft}
          change={setDraft}
          autoFocus={focusDraft}
          ready={ready}
          save={save}
          cancel={() => setDraft(null)}
        />
      )}
      {ready && !rows.length && !draft && (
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
                run={preset ? () => launch(preset) : attached(session) ? () => void manager.restartRun(session.id) : undefined}
              >
                {preset ? (
                  <>
                    <button type="button" className="run__act" title={`Edit "${name}"`}
                      aria-label={`Edit preset ${name}`} onClick={() => openDraft(preset)}>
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
                    run={attached(other) ? () => preset ? launch(preset, other) : void manager.restartRun(other.id) : undefined}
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
