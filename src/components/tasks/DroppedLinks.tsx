import { useId, useState } from "react";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import type { DroppedLinkRow, DroppedLinksGroup, DroppedLinksView } from "../../presentation/tasks";

/** The links a transfer drops, listed in its confirm. They are read there,
 * never pressed: the confirm has one question. */
export function DroppedLinks({ view }: { view: DroppedLinksView }) {
  return (
    <div className="tasks__dropped">
      <p className="tasks__dropped-words">{view.words}</p>
      <div className="tasks__dropped-lists">
        {view.groups.map((group) => (
          <Group key={group.kind} group={group} />
        ))}
      </div>
    </div>
  );
}

function Group({ group: { heading, count, rows, rest } }: { group: DroppedLinksGroup }) {
  const headId = useId();
  const [open, setOpen] = useState(false);
  return (
    <section aria-labelledby={headId}>
      <h3 id={headId} className="tasks__dropped-head">
        {heading} <span className="tasks__link-count">{count}</span>
      </h3>
      <ul className="tasks__dropped-rows">
        {rows.map((row) => (
          <Row key={row.key} row={row} />
        ))}
        {open && rest?.rows.map((row) => <Row key={row.key} row={row} />)}
      </ul>
      {rest && (
        <button type="button" className="tasks__link-fold" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? rest.less : rest.more}
        </button>
      )}
    </section>
  );
}

function Row({ row: { id, title, ring, through, mark } }: { row: DroppedLinkRow }) {
  return (
    <li className="tasks__dropped-row">
      {ring && <StatusRing {...ring} untitled />}
      <code className="tasks__row-id">{id}</code>
      <span className="tasks__link-words">
        {mark !== null && <span className="tasks__dropped-new">{mark}</span>}
        <span className="tasks__row-title" dir="auto">
          {title}
        </span>
        {through !== null && <span className="tasks__link-where">{through}</span>}
      </span>
    </li>
  );
}
