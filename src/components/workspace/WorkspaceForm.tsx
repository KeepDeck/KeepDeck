import { useId, useRef, useState } from "react";
import { useWorkspaceCreation, type WorkspaceCreate, type WorkspaceSave } from "../../app/useWorkspaceCreation";
import { useEscape } from "../../ui/useEscape";
import { noAutoCorrect } from "../../ui/inputProps";
import { workspaceFormStart, workspaceFormView } from "../../presentation/workspaceForm";
import "./WorkspaceForm.css";

interface WorkspaceFormProps {
  onCreate: WorkspaceCreate;
  save: WorkspaceSave;
  onCreated(): void;
  onCancel?(): void;
  focusName?: boolean;
  confirm?: { dir: string; onBack(): void };
}

export function WorkspaceForm({
  onCreate,
  save,
  onCreated,
  onCancel,
  focusName,
  confirm,
}: WorkspaceFormProps) {
  const [start] = useState(() => workspaceFormStart(confirm?.dir ?? null));
  const nameId = useId();
  const [name, setName] = useState(start.name);
  const creation = useWorkspaceCreation(onCreate, save, onCreated);
  const view = workspaceFormView(creation.state, name);
  const surface = useRef<HTMLFormElement>(null);
  const leave = confirm?.onBack ?? onCancel;
  const close = () => {
    creation.stop();
    leave?.();
  };
  useEscape(close, Boolean(leave), surface);
  // Every label shares the action's one cell, unseen but for the current one.
  const face = (
    <>
      <span>{view.actionLabel}</span>
      {view.actionLabels.map((label) => (
        <span key={label} className="workspace-form__sizer" data-label={label} aria-hidden />
      ))}
    </>
  );

  return (
    <form
      ref={surface}
      className={start.className}
      onSubmit={(e) => {
        e.preventDefault();
        if (view.canCreate) creation.submit({ name, folders: [] });
      }}
    >
      <h2 className="form__title">New project</h2>
      <fieldset className="workspace-form__fields" disabled={view.waiting}>
        <label className="form__label" htmlFor={nameId}>Project name</label>
        <input
          {...noAutoCorrect}
          id={nameId}
          className="form__input"
          autoFocus={focusName}
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
      </fieldset>

      {/* The action says it short to the eye. Mounted from the start, so a
          reader hears the words that arrive in it. */}
      <span className="kd-sr" role="status">{view.status}</span>
      {view.error && <p className="form__error" role="alert">{view.error}</p>}
      <div className="form__actions">
        {leave && (
          <button type="button" className="form__cancel" onClick={close}>
            {start.leave}
          </button>
        )}
        {view.retrySave ? (
          <button type="button" className="form__create workspace-form__action" onClick={creation.retry}>
            {face}
          </button>
        ) : (
          <button type="submit" className="form__create workspace-form__action" disabled={!view.canCreate}>
            {face}
          </button>
        )}
      </div>
    </form>
  );
}
