import { useHistoryStorage } from "../../app/useHistoryStorage";
import { useSessionOwners } from "../../app/useSessionOwners";
import { storageView } from "../../presentation/historyStorageView";
import type { SettingsSectionProps } from "./sections";

/**
 * Storage ([F6]): what the terminals' history takes on the disk — the total,
 * and a list by session to open. Asked of the core while the section is
 * shown and the window visible; what is said is the presentation's. Hidden,
 * it renders nothing and names no session.
 */
export function StorageSection({ active }: SettingsSectionProps) {
  const read = useHistoryStorage(active);
  const owners = useSessionOwners();
  if (!active) return null;
  const view = storageView(read, owners());

  if (view.kind === "note") {
    return (
      <>
        <span className="form__label">Terminal history</span>
        <span className={`settings__hint${view.warn ? " settings__hint--warn" : ""}`}>{view.text}</span>
      </>
    );
  }
  return (
    <>
      <span className="form__label">Terminal history</span>
      <span className="settings__value" aria-label="Terminal history size">
        {view.total}
      </span>
      <span className="settings__hint">{view.measure}</span>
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
  );
}
