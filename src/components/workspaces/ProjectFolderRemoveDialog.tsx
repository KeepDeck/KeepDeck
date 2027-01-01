import { useId, useLayoutEffect, useRef } from "react";
import {
  FOLDER_REMOVAL_WORDS,
  type folderRemovalView,
  type folderUsageRows,
} from "../../presentation/workspacesWindowView";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { useEscape, useHeldEnterGuard } from "../../ui/useEscape";

export function ProjectFolderRemoveDialog({
  path,
  worktrees,
  view,
  onDismiss,
  onRetry,
  onConfirm,
}: {
  path: string;
  worktrees: readonly string[];
  view: ReturnType<typeof folderRemovalView>;
  onDismiss(): void;
  onRetry(): void;
  onConfirm(): void;
}) {
  const title = useId();
  const surface = useRef<HTMLDivElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  useEscape(onDismiss, !view.busy, surface);
  useHeldEnterGuard();
  useLayoutEffect(() => {
    const dialog = surface.current;
    if (dialog && (dialog === document.activeElement || !dialog.contains(document.activeElement))) {
      (back.current ?? dialog).focus({ preventScroll: true });
    }
  });
  return (
    <ModalOverlay>
      <div
        ref={surface}
        className="confirm workspaces__remove-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        tabIndex={-1}
      >
        <h2 className="confirm__title" id={title}>{view.title}</h2>
        <p className="workspaces__remove-path kd-selectable">{path}</p>
        <p className="confirm__message kd-selectable" role={view.refusal ? "alert" : "status"}>{view.message}</p>
        <ProjectFolderUsers users={view.users} />
        {view.confirm && worktrees.length > 0 && (
          <>
            <h3>{FOLDER_REMOVAL_WORDS.keptWorktrees}</h3>
            <ul className="workspaces__remove-list">
              {worktrees.map((tree) => <li className="workspaces__remove-path kd-selectable" key={tree}>{tree}</li>)}
            </ul>
          </>
        )}
        {!view.busy && (
          <div className="confirm__actions">
            <button type="button" className="form__cancel" ref={back} onClick={onDismiss}>
              {view.confirm ? FOLDER_REMOVAL_WORDS.cancel : FOLDER_REMOVAL_WORDS.back}
            </button>
            {view.retry && (
              <button type="button" className="form__create" onClick={onRetry}>{FOLDER_REMOVAL_WORDS.retry}</button>
            )}
            {view.confirm && (
              <button type="button" className="form__create" onClick={onConfirm}>{FOLDER_REMOVAL_WORDS.remove}</button>
            )}
          </div>
        )}
      </div>
    </ModalOverlay>
  );
}

export function ProjectFolderUsers({ users }: { users: ReturnType<typeof folderUsageRows> }) {
  if (!users.length) return null;
  return (
    <ul className="workspaces__remove-list">
      {users.map((user) => (
        <li key={user.key}>
          <strong>{user.team ? <>{user.team} · {user.label}</> : user.label}</strong>
          <div className="workspaces__remove-path kd-selectable">{user.path}</div>
        </li>
      ))}
    </ul>
  );
}
