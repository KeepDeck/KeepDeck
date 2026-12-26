import { DisclosureChevron } from "@keepdeck/ui-kit";
import type { BoundSessionRow } from "../../domain/journal";
import type { TaskSession, TaskSessionsView } from "../../presentation/tasks";
import { AgentGlyph } from "../../ui/AgentGlyph";
import { Marked } from "../../ui/Marked";
import { MomentText } from "./MomentText";

interface TaskSessionsProps {
  view: TaskSessionsView;
  /** The heading of more than are shown unasked. */
  onToggle(): void;
  /** A session's transcript. */
  onOpen(row: BoundSessionRow): void;
}

/** The sessions the task is named in: who worked on it, for which team and
 * when, each with what stands around the task's key in it. */
export function TaskSessions({ view, onToggle, onOpen }: TaskSessionsProps) {
  return (
    <div className="tasks__card-heading tasks__sessions">
      {view.folds ? (
        <h4 className="tasks__card-heading-title">
          <button type="button" className="tasks__section tasks__section--toggle" aria-expanded={!view.folded} onClick={onToggle}>
            {view.heading}
            <DisclosureChevron open={!view.folded} />
          </button>
        </h4>
      ) : (
        <h4 className="tasks__section">{view.heading}</h4>
      )}
      {view.rows.map((session) => (
        <SessionLine key={session.key} session={session} onOpen={onOpen} />
      ))}
    </div>
  );
}

function SessionLine({ session, onOpen }: { session: TaskSession; onOpen(row: BoundSessionRow): void }) {
  return (
    <button type="button" className="tasks__session" onClick={() => onOpen(session.row)}>
      <span className="tasks__session-agent" role="img" aria-label={session.agent.label}>
        <AgentGlyph icon={session.agent.icon} />
      </span>
      <span className="tasks__session-words">
        <span className="tasks__comment-who">
          <b>{session.title}</b>
          {session.team !== null && ` · ${session.team}`} · <MomentText moment={session.when} />
        </span>
        <span className="tasks__session-piece">
          <Marked pieces={session.parts} />
        </span>
      </span>
    </button>
  );
}
