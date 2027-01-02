import { useId, useLayoutEffect, useRef } from "react";
import {
  FOLDER_REMOVAL_WORDS,
  WORKSPACES_WORDS,
  type folderDialogView,
  type folderUsageRows,
} from "../../presentation/workspacesWindowView";
import { ButtonLabel } from "@keepdeck/ui-kit/Button";
import { Button } from "../../ui/Button";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { useEscape, useHeldEnterGuard } from "../../ui/useEscape";

export function ProjectFolderUsageDialog({
  path,
  view,
  onDismiss,
  onRetry,
  removal,
  onOpenTeam,
}: {
  path: string;
  view: ReturnType<typeof folderDialogView>;
  onDismiss(): void;
  onRetry(): void;
  removal?: { worktrees: readonly string[]; onConfirm(): void };
  onOpenTeam?: (teamId: string) => void;
}) {
  const title = useId();
  const surface = useRef<HTMLDivElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const confirmation = view.confirm ? removal : undefined;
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
        className="confirm workspaces__folder-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        tabIndex={-1}
      >
        <h2 className="confirm__title" id={title}>{view.title}</h2>
        <p className="workspaces__folder-dialog-path kd-selectable">{path}</p>
        {view.message && (
          <p className="confirm__message kd-selectable" role={view.refusal ? "alert" : "status"}>{view.message}</p>
        )}
        {/* Shown by the button that was pressed; said here. */}
        <span className="kd-sr" role="status">{view.progress ?? ""}</span>
        <ProjectFolderUsers users={view.users} onOpenTeam={onOpenTeam} />
        {confirmation && confirmation.worktrees.length > 0 && (
          <>
            <h3>{FOLDER_REMOVAL_WORDS.keptWorktrees}</h3>
            <ul className="workspaces__folder-dialog-list">
              {confirmation.worktrees.map((tree) => <li className="workspaces__folder-dialog-path kd-selectable" key={tree}>{tree}</li>)}
            </ul>
          </>
        )}
        {/* Refused with `aria-disabled`, so the pressed button keeps the keyboard. */}
        <div className="confirm__actions">
          <button type="button" className="form__cancel" ref={back} aria-disabled={view.busy} onClick={onDismiss}>
            {confirmation ? FOLDER_REMOVAL_WORDS.cancel : FOLDER_REMOVAL_WORDS.back}
          </button>
          {view.retry && (
            <button type="button" className="form__create" aria-disabled={view.checkingAgain} onClick={onRetry}>
              <ButtonLabel
                text={view.checkingAgain ? FOLDER_REMOVAL_WORDS.checking : FOLDER_REMOVAL_WORDS.retry}
                alternatives={[FOLDER_REMOVAL_WORDS.retry, FOLDER_REMOVAL_WORDS.checking]}
              />
            </button>
          )}
          {confirmation && (
            <button type="button" className="form__create" aria-disabled={view.removing} onClick={confirmation.onConfirm}>
              <ButtonLabel
                text={view.removing ? FOLDER_REMOVAL_WORDS.removing : FOLDER_REMOVAL_WORDS.remove}
                alternatives={[FOLDER_REMOVAL_WORDS.remove, FOLDER_REMOVAL_WORDS.removing]}
              />
            </button>
          )}
        </div>
      </div>
    </ModalOverlay>
  );
}

export function ProjectFolderUsers({ users, onOpenTeam }: {
  users: ReturnType<typeof folderUsageRows>;
  onOpenTeam?: (teamId: string) => void;
}) {
  if (!users.length) return null;
  return (
    <ul className="workspaces__folder-dialog-list">
      {users.map(({ key, team, teamLink, label, path }) => (
        <li key={key}>
          {team && teamLink && onOpenTeam ? (
            <>
              <Button variant="ghost" size="sm" label={WORKSPACES_WORDS.openTeam(team)} onClick={() => onOpenTeam(teamLink)}>
                {team}
              </Button>
              <strong> · {label}</strong>
            </>
          ) : <strong>{team ? <>{team} · {label}</> : label}</strong>}
          <div className="workspaces__folder-dialog-path kd-selectable">{path}</div>
        </li>
      ))}
    </ul>
  );
}
