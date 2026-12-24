import type { ReactNode } from "react";
import { TASK_DETAIL_WORDS, type CardField, type PaletteKind, type TaskDetailView } from "../../presentation/tasks";
import { Button } from "../../ui/Button";
import { RemoveButton } from "../../ui/RemoveButton";
import { AddButton } from "./AddButton";
import { HandInLine } from "./HandInLine";
import { TaskLink } from "./TaskLink";

/** The open task's other properties: under the brief on a narrow card, each
 * its name beside its value; on a roomy one with the status, the labels after
 * the priority and each other in a row of its own (tasks.css). */
export function CardFields({
  view,
  roomy,
  onOpenPalette,
  onTakeOff,
  onOpenArtifact,
  onAttach,
  onShowComment,
  refusedIn,
}: {
  view: TaskDetailView;
  roomy: boolean;
  onOpenPalette(palette: "label" | "artifact"): void;
  onTakeOff(palette: PaletteKind, value: string): void;
  onOpenArtifact(slug: string): void;
  onAttach(slug: string): void;
  onShowComment(n: number): void;
  /** Why the last change of a field was refused, drawn. */
  refusedIn(field: CardField): ReactNode;
}) {
  const handIn = view.handIn?.place === "props" && (
    <div key="hand-in" className="tasks__prop">
      <dt className="tasks__prop-label">{view.handIn.words.label}</dt>
      <dd className="tasks__hand-in">
        <HandInLine words={view.handIn.words} onShowComment={onShowComment} />
      </dd>
    </div>
  );
  const labels = (
    <div key="labels" className="tasks__prop tasks__prop--labels">
      <dt className="tasks__prop-label">{TASK_DETAIL_WORDS.labels}</dt>
      <dd className="tasks__chips">
        {view.labels.map((item) => (
          <span key={item.label} className="kd-tag tasks__label--edit">
            <span className="kd-one-line" title={item.label}>
              {item.label}
            </span>
            <RemoveButton size="sm" label={item.removeLabel} onClick={() => onTakeOff("label", item.label)} />
          </span>
        ))}
        <AddButton label={TASK_DETAIL_WORDS.addLabel} onClick={() => onOpenPalette("label")} />
        {refusedIn("label")}
      </dd>
    </div>
  );
  const copies = view.copies.map((row) => (
    <div key={row.label} className="tasks__prop">
      <dt className="tasks__prop-label">{row.label}</dt>
      <dd className="tasks__chips">
        {row.tasks.map((other) => (
          <TaskLink key={other.id} id={other.id} className="kd-tag kd-tag--outline">
            <LinkedTaskWords task={other} />
          </TaskLink>
        ))}
        {row.gone && <span className="tasks__muted">{row.gone}</span>}
      </dd>
    </div>
  ));
  const artifacts = (
    <div key="artifacts" className="tasks__prop tasks__prop--artifacts">
      <dt className="tasks__prop-label">{TASK_DETAIL_WORDS.artifacts}</dt>
      <dd className="tasks__chips">
        {view.artifacts.map((artifact) => (
          <span key={artifact.slug} className="kd-tag kd-tag--outline tasks__tag--artifact">
            {/* The title opens it; the slug is the durable half a
                teammate is given. One the registry does not hold
                still reads, and has nothing to open: it stays in the
                keyboard's and a reader's way, as its tip says why. */}
            <button
              type="button"
              className={artifact.className}
              aria-disabled={!artifact.known}
              title={artifact.openTitle}
              onClick={artifact.known ? () => onOpenArtifact(artifact.slug) : undefined}
            >
              {artifact.title}
            </button>
            {artifact.version !== null && <span className="tasks__artifact-version">{artifact.version}</span>}
            <RemoveButton size="sm" label={artifact.detachLabel} onClick={() => onTakeOff("artifact", artifact.slug)} />
          </span>
        ))}
        {view.canAttach ? (
          <AddButton label={TASK_DETAIL_WORDS.addArtifact} onClick={() => onOpenPalette("artifact")} />
        ) : (
          view.attachEmpty && (
            <span className="tasks__muted" title={view.attachEmpty.title}>
              {view.attachEmpty.text}
            </span>
          )
        )}
        {view.named !== null && (
          <div className="tasks__named" role="group" aria-label={view.named.heading}>
            <span className="tasks__muted">{view.named.heading}</span>
            {view.named.artifacts.map((artifact) => (
              <span key={artifact.slug} className="tasks__named-artifact">
                <button type="button" className="tasks__link" title={artifact.openTitle} onClick={() => onOpenArtifact(artifact.slug)}>
                  {artifact.title}
                </button>
                <Button variant="ghost" size="sm" label={artifact.attachLabel} onClick={() => onAttach(artifact.slug)}>
                  + {TASK_DETAIL_WORDS.attach}
                </Button>
              </span>
            ))}
          </div>
        )}
        {refusedIn("artifact")}
      </dd>
    </div>
  );
  return <dl className="tasks__props">{roomy ? [labels, artifacts, handIn, copies] : [handIn, labels, copies, artifacts]}</dl>;
}

/** A task this one is linked to, as its field names it: the key, then the
 * title, whole. */
function LinkedTaskWords({ task }: { task: { id: string; title: string } }) {
  return (
    <span>
      <span className="tasks__link-key">{task.id}</span> · {task.title}
    </span>
  );
}
