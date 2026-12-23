import type { ReactNode } from "react";
import { DisclosureChevron, StatusBar, StatusRing } from "@keepdeck/ui-kit";
import type { LinkRowView, LinksChoice, LinksLineView, PaletteKind } from "../../presentation/tasks";
import { RemoveButton } from "../../ui/RemoveButton";
import { AddButton } from "./AddButton";
import { Holder } from "./RowMarks";
import { TaskLink } from "./TaskLink";

/** The kinds of tasks the open one is linked to, each opening its list under
 * the line, and the + that links more. */
export function CardLinksLine({
  line,
  onChoose,
  onAdd,
  refusal,
}: {
  line: LinksLineView;
  onChoose(choice: LinksChoice): void;
  onAdd(): void;
  /** Why the last link was refused, drawn. */
  refusal: ReactNode;
}) {
  return (
    <div className="tasks__links">
      {line.closable !== null && <p className="tasks__links-closable">{line.closable}</p>}
      {line.held !== null && (
        <p className="tasks__links-held">
          {line.held.map((piece, at) =>
            "task" in piece ? (
              <TaskLink key={at} id={piece.task} className="tasks__link">
                {piece.task}
              </TaskLink>
            ) : (
              piece.text
            ),
          )}
        </p>
      )}
      <div className="tasks__links-line">
        {line.tabs.map((tab) => (
          <button key={tab.kind} type="button" className={tab.className} aria-expanded={tab.open} onClick={() => onChoose(tab.press)}>
            {tab.label} <b>{tab.count}</b>
          </button>
        ))}
        <AddButton label={line.add.label} onClick={onAdd} />
        {line.ready !== null && <span className="tasks__muted">{line.ready}</span>}
      </div>
      {refusal}
    </div>
  );
}

/** A line of the open list. */
export function CardLinkRow({
  link,
  onChoose,
  onRemove,
}: {
  link: LinkRowView;
  onChoose(choice: LinksChoice): void;
  onRemove(from: PaletteKind, taskId: string): void;
}) {
  switch (link.kind) {
    case "progress":
      return (
        <div className={link.className}>
          <p className="tasks__links-progress-words">
            <span>{link.progress.summary}</span>
            {link.progress.composition !== null && <span className="tasks__muted">{link.progress.composition}</span>}
          </p>
          <StatusBar parts={link.progress.parts} label={link.progress.label} className="tasks__subtasks-bar tasks__subtasks-bar--wide" />
        </div>
      );
    case "task": {
      const { remove } = link;
      return (
        <div className={link.className}>
          <TaskLink id={link.id} className="tasks__link-open" placeClassName="tasks__link-place" show={link.show ?? undefined}>
            <StatusRing {...link.ring} untitled />
            <code className="tasks__row-id">{link.id}</code>
            <span className="tasks__link-words">
              <span className="tasks__row-title" dir="auto">
                {link.title}
              </span>
              {link.where !== null && <span className="tasks__link-where">{link.where}</span>}
            </span>
            {link.count && (
              <span className="tasks__link-count" role="img" aria-label={link.count.label}>
                {link.count.text}
              </span>
            )}
            <Holder holder={link.holder} untitled />
          </TaskLink>
          {remove && <RemoveButton label={remove.label} onClick={() => onRemove(remove.from, link.id)} />}
        </div>
      );
    }
    case "failed":
      return <p className={`${link.className} tasks__link-failed`}>{link.words}</p>;
    case "fold":
      return (
        <div className={link.className}>
          <button type="button" className="tasks__link-fold" aria-expanded={link.open} onClick={() => onChoose(link.press)}>
            <DisclosureChevron open={link.open} />
            {link.words}
          </button>
        </div>
      );
    case "chain":
      return (
        <p className={`${link.className} tasks__link-chain`}>
          <span>{link.words}</span>
          {link.tasks.map((task) => (
            <TaskLink key={task.id} id={task.id} className="tasks__link">
              <span className="tasks__link-key">{task.id}</span> · {task.title}
            </TaskLink>
          ))}
        </p>
      );
  }
}
