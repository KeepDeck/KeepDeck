import { Fragment, useId, useSyncExternalStore } from "react";
import { useDiscussionStorage } from "../../app/useDiscussionStorage";
import { useRuntimePart } from "../../app/runtimeContext";
import type { DiscussionStorage } from "../../domain/settings/discussionStorage";
import { discussionStorageView, storageWords as words } from "../../presentation/discussionStorageView";
import type { SettingsSectionProps } from "./sections";

function Usage({ report }: { report: DiscussionStorage }) {
  const store = useRuntimePart("deckStore");
  const { workspaces } = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const names = new Map(workspaces.map(ws => [ws.id, ws.name]));
  const view = discussionStorageView(report, names);
  return (
    <>
      <span className="settings__value">{view.usage}</span>
      <span className="settings__hint">{view.policy}</span>
      {view.warnings.map((text, index) => (
        <span key={index} className="settings__hint settings__hint--warn">{text}</span>
      ))}
      {view.rows.length > 0 && (
        <details className="settings__breakdown">
          <summary>{words.usage}</summary>
          <ul className="settings__breakdown-list">
            {view.rows.map(row => (
              <li key={row.key} className="settings__breakdown-row">
                <span className="settings__breakdown-label">{row.name}</span>
                <span className="settings__breakdown-size">{row.size}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      <span className="settings__hint">{view.disk}</span>
    </>
  );
}

export function DiscussionStorageSection({ active }: SettingsSectionProps) {
  const model = useDiscussionStorage(active);
  const id = useId();
  if (!active) return null;
  const { report, status, values, busy } = model;
  const feedback = model.invalid ? words.invalid : status === "ready" ? null : words[status];
  const warn = model.invalid || status === "conflict" || status === "failed" || status === "unavailable";
  return (
    <>
      <span className="form__label">{words.title}</span>
      <span className="settings__hint">{words.retention} {words.cleanup}</span>
      {report && <Usage report={report} />}
      {values && (["workspaceMib", "profileMib"] as const).map(field => (
        <Fragment key={field}>
          <label className="form__label" htmlFor={id + field}>
            {field === "workspaceMib" ? words.workspace : words.profile}
          </label>
          <input
            id={id + field}
            className="form__input settings__number"
            type="number" min={1} step={1}
            value={values[field]} disabled={!model.editable}
            onChange={event => model.change(field, event.target.value)}
          />
        </Fragment>
      ))}
      <div className="form__types">
        {report && (
          <button type="button" className="form__type" disabled={!model.canSave} onClick={() => void model.save()}>
            {words.save}
          </button>
        )}
        <button type="button" className="form__type" disabled={busy} onClick={model.reload}>
          {model.editing ? words.reload : words.retry}
        </button>
      </div>
      {feedback && (
        <span role="status" className={warn ? "settings__hint settings__hint--warn" : "settings__hint"}>
          {feedback}
        </span>
      )}
    </>
  );
}
