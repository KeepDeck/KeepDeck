import { useEffect, useState } from "react";
import { useHistoryCleanup, useHistoryCleanupActions } from "../../app/useHistoryCleanup";
import { useHistoryStorage } from "../../app/useHistoryStorage";
import { useSessionOwners } from "../../app/useSessionOwners";
import { CLEAR_CONFIRM, cleanupView } from "../../presentation/historyCleanupView";
import { storageView } from "../../presentation/historyStorageView";
import { ConfirmDialog } from "../../ui/ConfirmDialog";
import type { SettingsSectionProps } from "./sections";

/**
 * Storage ([F6]): what the terminals' history takes on the disk — the total,
 * and a list by session to open — and its cleanup: clearing the oldest
 * history of every terminal, once confirmed, and retrying the removals that
 * failed. The size is asked of the core while the section is shown and the
 * window visible; the cleanup is the app's, so it outlives the dialog; what
 * is said is the presentation's. Hidden, it renders nothing and names no
 * session.
 */
export function StorageSection({ active }: SettingsSectionProps) {
  const cleanup = useHistoryCleanup();
  const cleanupActions = useHistoryCleanupActions();
  const { read, fresh } = useHistoryStorage(active, cleanup.generation);
  const owners = useSessionOwners();
  // The confirmation is this section's own: leaving it drops the question.
  const [confirming, setConfirming] = useState(false);
  useEffect(() => {
    if (!active) setConfirming(false);
  }, [active]);
  if (!active) return null;
  const view = storageView(read, owners());
  const actions = cleanupView(cleanup, read, fresh);

  return (
    <>
      <span className="form__label">Terminal history</span>
      {view.kind === "note" ? (
        <span className={`settings__hint${view.warn ? " settings__hint--warn" : ""}`}>{view.text}</span>
      ) : (
        <>
          <span className="settings__value" aria-label="Terminal history size">
            {view.total}
          </span>
          <span className="settings__hint">{view.measure}</span>
          {view.warnings.map((text) => (
            <span key={text} className="settings__hint settings__hint--warn">
              {text}
            </span>
          ))}
          {view.rows.length > 0 && (
            <details className="settings__breakdown">
              <summary>By session</summary>
              <ul className="settings__breakdown-list">
                {view.rows.map((row) => (
                  <li key={row.key} className="settings__breakdown-row">
                    <span className="settings__breakdown-label">{row.label}</span>
                    <span className="settings__breakdown-size">{row.size}</span>
                    {row.leaving && <span className="settings__breakdown-mark">removal pending</span>}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </>
      )}

      <span className="form__label">Cleanup</span>
      <div className="form__types">
        <button
          type="button"
          className="form__type"
          disabled={!actions.canClear}
          onClick={() => setConfirming(true)}
        >
          Clear old history…
        </button>
        {actions.canRetry && (
          <button type="button" className="form__type" onClick={() => void cleanupActions.retry()}>
            Retry failed removals
          </button>
        )}
      </div>
      {actions.running !== null && <span className="settings__hint">{actions.running}</span>}
      {actions.notes.map((note) => (
        <span key={note.text} className={`settings__hint${note.warn ? " settings__hint--warn" : ""}`}>
          {note.text}
        </span>
      ))}

      {confirming && (
        <ConfirmDialog
          {...CLEAR_CONFIRM}
          destructive
          confirmDisabled={!actions.canClear}
          onConfirm={() => {
            setConfirming(false);
            void cleanupActions.clear();
          }}
          onCancel={() => setConfirming(false)}
        />
      )}
    </>
  );
}
