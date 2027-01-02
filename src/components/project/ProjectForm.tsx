import { useId, useRef, useState } from "react";
import { ButtonLabel } from "@keepdeck/ui-kit/Button";
import { useProjectCreation, type ProjectCreate, type ProjectSave } from "../../app/useProjectCreation";
import { useEscape } from "../../ui/useEscape";
import { noAutoCorrect } from "../../ui/inputProps";
import { projectFormStart, projectFormView } from "../../presentation/projectForm";
import "./ProjectForm.css";

interface ProjectFormProps {
  onCreate: ProjectCreate;
  save: ProjectSave;
  onCreated(): void;
  onCancel?(): void;
  focusName?: boolean;
  confirm?: { dir: string; onBack(): void };
}

export function ProjectForm({
  onCreate,
  save,
  onCreated,
  onCancel,
  focusName,
  confirm,
}: ProjectFormProps) {
  const [start] = useState(() => projectFormStart(confirm?.dir ?? null));
  const nameId = useId();
  const [name, setName] = useState(start.name);
  const creation = useProjectCreation(onCreate, save, onCreated);
  const view = projectFormView(creation.state, name);
  const surface = useRef<HTMLFormElement>(null);
  const leave = confirm?.onBack ?? onCancel;
  const close = () => {
    creation.stop();
    leave?.();
  };
  useEscape(close, Boolean(leave), surface);
  const face = <ButtonLabel text={view.actionLabel} alternatives={view.actionLabels} />;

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
      <fieldset className="project-form__fields" disabled={view.waiting}>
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
          <button type="button" className="form__create" onClick={creation.retry}>
            {face}
          </button>
        ) : (
          <button type="submit" className="form__create" disabled={!view.canCreate}>
            {face}
          </button>
        )}
      </div>
    </form>
  );
}
