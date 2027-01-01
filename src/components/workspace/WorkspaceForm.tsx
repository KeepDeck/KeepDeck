import { useId, useRef, useState } from "react";
import { useWorkspaceCreation, type WorkspaceCreate, type WorkspaceSave } from "../../app/useWorkspaceCreation";
import { useEscape } from "../../ui/useEscape";
import { noAutoCorrect } from "../../ui/inputProps";
import { SuggestedInput } from "../../ui/SuggestedInput";
import { workspaceFormStart, workspaceFormView } from "../../presentation/workspaceForm";
import { ProjectFoldersField } from "./ProjectFoldersField";
import "./WorkspaceForm.css";

interface WorkspaceFormProps {
  onCreate: WorkspaceCreate;
  save: WorkspaceSave;
  onCreated(): void;
  onCancel?(): void;
  pickFolder(title: string): Promise<string | null>;
  inspectDir(path: string): Promise<{ isRepo: boolean; branch: string | null }>;
  confirm?: { dir: string; onBack(): void };
}

export function WorkspaceForm({
  onCreate,
  save,
  onCreated,
  onCancel,
  pickFolder,
  inspectDir,
  confirm,
}: WorkspaceFormProps) {
  const [start] = useState(() => workspaceFormStart(confirm?.dir ?? null));
  const nameId = useId();
  const [name, setName] = useState(start.name);
  const [folders, setFolders] = useState(start.folders);
  const [worktreeDir, setWorktreeDir] = useState("");
  const creation = useWorkspaceCreation(onCreate, save, onCreated);
  const view = workspaceFormView(creation.state, name, folders);
  const surface = useRef<HTMLFormElement>(null);
  const leave = confirm?.onBack ?? onCancel;
  const close = () => {
    creation.stop();
    leave?.();
  };
  useEscape(close, Boolean(leave), surface);

  const chooseWorktreeDir = async () => {
    const selected = await pickFolder("Choose a base folder for agent worktrees");
    if (selected !== null) setWorktreeDir(selected);
  };

  return (
    <form
      ref={surface}
      className={start.className}
      onSubmit={(e) => {
        e.preventDefault();
        if (view.canCreate) creation.submit({ name, folders, worktreeBaseDir: worktreeDir });
      }}
    >
      <h2 className="form__title">New project</h2>
      <fieldset className="workspace-form__fields" disabled={view.waiting}>
        <label className="form__label" htmlFor={nameId}>Project name</label>
        <input
          {...noAutoCorrect}
          id={nameId}
          className="form__input"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <ProjectFoldersField
          paths={folders}
          onChange={setFolders}
          pickFolder={pickFolder}
          inspectDir={inspectDir}
        />
        <span className="form__label">Worktree directory (optional)</span>
        <div className="form__path">
          <SuggestedInput
            value={worktreeDir}
            suggestion=""
            onChange={setWorktreeDir}
            className="form__path-field"
            placeholder="Teams use their working folder"
            ariaLabel="Worktree directory"
            clearTitle="Clear worktree directory"
          />
          <button type="button" className="form__dir-btn" onClick={chooseWorktreeDir}>
            Choose…
          </button>
        </div>
      </fieldset>

      {view.status && <p className="workspace-form__status" role="status">{view.status}</p>}
      {view.error && <p className="form__error" role="alert">{view.error}</p>}
      <div className="form__actions">
        {leave && (
          <button type="button" className="form__cancel" onClick={close}>
            {start.leave}
          </button>
        )}
        {view.retrySave ? (
          <button type="button" className="form__create" onClick={creation.retry}>
            Retry save
          </button>
        ) : (
          <button type="submit" className="form__create" disabled={!view.canCreate}>
            Create project
          </button>
        )}
      </div>
    </form>
  );
}
