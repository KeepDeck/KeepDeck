import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { useGlance, type GlanceSource } from "../../app/tasks/useGlance";
import { TaskRefs } from "./TaskLink";
import { TaskText } from "./TaskText";

/** A task at a glance. The pointer goes through it: there is nothing to press,
 * and the keys its texts name are plain words. */
export function TaskGlance({ id, glances }: { id: string; glances: GlanceSource }) {
  const view = useGlance(id, glances);
  if (view === null) return null;
  return (
    <div role="tooltip">
      <p className="tasks__glance-head">
        <StatusRing {...view.ring} />
        <b>{view.status}</b>
        <span className="tasks__glance-facts">{view.facts}</span>
        <code className="tasks__row-id">{view.id}</code>
      </p>
      <p className="tasks__glance-title" dir="auto">
        {view.title}
      </p>
      {view.path !== null && <p className="tasks__muted">{view.path}</p>}
      {view.progress !== null && <p className="tasks__muted">{view.progress}</p>}
      {view.holds.map((said) => (
        <p key={said} className="tasks__glance-waits">
          {said}
        </p>
      ))}
      {view.labels.length > 0 && (
        <p className="tasks__glance-labels">
          {view.labels.map((label) => (
            <span key={label} className="kd-tag">
              {label}
            </span>
          ))}
        </p>
      )}
      <TaskRefs value={null}>
        {view.brief !== null && <TaskText text={view.brief} className="tasks__glance-text" onOpenUrl={goesNowhere} />}
        {view.comment !== null && (
          <div className="tasks__glance-comment">
            <b>{view.comment.by}</b>
            <TaskText text={view.comment.text} className="tasks__glance-text" onOpenUrl={goesNowhere} />
          </div>
        )}
      </TaskRefs>
    </div>
  );
}

/** No link in a glance can be pressed. */
function goesNowhere(): void {}
