import { useId, useLayoutEffect, useRef } from "react";
import { ButtonLabel } from "@keepdeck/ui-kit/Button";
import { FOLDER_CHANGE_WORDS, type folderChangeView } from "../../presentation/projectFolderChangeView";
import { WORKSPACES_WORDS } from "../../presentation/workspacesWindowView";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { useEscape, useHeldEnterGuard } from "../../ui/useEscape";
import { ProjectFolderUsers } from "./ProjectFolderUsageDialog";

export function ProjectFolderChangeDialog({
  view,
  onChoose,
  onDismiss,
  onConfirm,
}: {
  view: ReturnType<typeof folderChangeView>;
  onChoose(): void;
  onDismiss(): void;
  onConfirm(): void;
}) {
  const title = useId();
  const message = useId();
  const surface = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEscape(onDismiss, view.cancel, surface);
  useHeldEnterGuard();
  useLayoutEffect(() => {
    const dialog = surface.current;
    if (dialog && (dialog === document.activeElement || !dialog.contains(document.activeElement))) {
      (cancel.current ?? dialog).focus({ preventScroll: true });
    }
  });
  return (
    <ModalOverlay>
      <div
        ref={surface}
        className="confirm workspaces__folder-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        aria-describedby={message}
        tabIndex={-1}
      >
        <h2 className="confirm__title" id={title}>{view.title}</h2>
        <dl className="workspaces__folder-change-paths">
          <div>
            <dt>{FOLDER_CHANGE_WORDS.current}</dt>
            <dd className="workspaces__folder-dialog-path kd-selectable">{view.current}</dd>
          </div>
          {view.selected !== null && (
            <div>
              <dt>{FOLDER_CHANGE_WORDS.selected}</dt>
              <dd className="workspaces__folder-dialog-path kd-selectable">{view.selected}</dd>
            </div>
          )}
        </dl>
        <p id={message} className="confirm__message kd-selectable" role={view.alert ? "alert" : "status"}>{view.message}</p>
        <span className="kd-sr" role="status">{view.progress ?? ""}</span>
        {view.users && view.users.length > 0 && (
          <>
            <h3>{FOLDER_CHANGE_WORDS.users}</h3>
            <ProjectFolderUsers users={view.users} />
          </>
        )}
        {view.worktrees && (
          <>
            <h3>{view.worktrees.title}</h3>
            <ul className="workspaces__folder-dialog-list">
              {view.worktrees.paths.map((path) => <li className="workspaces__folder-dialog-path kd-selectable" key={path}>{path}</li>)}
            </ul>
          </>
        )}
        {/* Refused with `aria-disabled`, so the pressed button keeps the keyboard. */}
        <div className="confirm__actions">
          <button type="button" className="form__cancel" ref={cancel} aria-disabled={!view.cancel} onClick={onDismiss}>
            {FOLDER_CHANGE_WORDS.cancel}
          </button>
          {view.choose && (
            <button type="button" className={view.confirm ? "form__cancel" : "form__create"} aria-disabled={view.waiting} onClick={onChoose}>
              {WORKSPACES_WORDS.choose}
            </button>
          )}
          {view.confirm && (
            <button type="button" className="form__create" aria-disabled={view.waiting} onClick={onConfirm}>
              <ButtonLabel
                text={view.saving ? FOLDER_CHANGE_WORDS.saving : view.confirm.label}
                alternatives={[view.confirm.label, FOLDER_CHANGE_WORDS.saving]}
              />
            </button>
          )}
        </div>
      </div>
    </ModalOverlay>
  );
}
