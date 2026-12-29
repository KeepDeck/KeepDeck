import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { NoticeThread, ReviewChoice, ReviewDestination } from "../app/reviewNotices";
import { useReviewTasks, type TaskDoors } from "../app/useReviewTasks";
import type { Workspace } from "../domain/deck";
import { reviewLocation, reviewTitle, reviewUnavailable } from "../presentation/reviewNoticeWords";
import { Button } from "../ui/Button";
import { CloseButton } from "../ui/CloseButton";
import { ModalOverlay } from "../ui/ModalOverlay";
import { useEscape } from "../ui/useEscape";

function label({ location }: ReviewChoice) {
  return location ? reviewLocation(location.path, location.side, location.lines) : "General comment";
}

interface Props extends Omit<TaskDoors, "workspace"> {
  review: ReviewDestination;
  workspace: Workspace | null;
  canClose: boolean;
  onClose(): void;
}

export function ReviewDialog({ review, workspace, tasks, onOpenTask, canClose, onClose }: Props) {
  const surface = useRef<HTMLDivElement>(null);
  useEscape(onClose, canClose, surface);
  const live = useSyncExternalStore(review.subscribe, review.current);
  const [unavailable, setUnavailable] = useState(false);
  const [choice, choose] = useState(review.choices[0]);
  const title = reviewTitle(review.number);
  const allowed = live && !unavailable && workspace?.id === review.workspace.id
    && workspace.instance === review.workspace.instance;
  return (
    <ModalOverlay>
      <div className="review-dialog kd-float" role="dialog" aria-modal="true" aria-label={title} ref={surface}>
        <header>
          <h2>{title}</h2>
          <CloseButton label="Close review" onClick={onClose} autoFocus />
        </header>
        {allowed ? <>
          {review.choices.length > 1 && (
            <select className="form__input" aria-label="Discussion" value={choice.thread}
              onChange={event => choose(review.choices[event.currentTarget.selectedIndex])}>
              {review.choices.map((item, index) =>
                <option key={item.thread} value={item.thread}>{index + 1}. {label(item)}</option>)}
            </select>
          )}
          <Discussion key={choice.thread} review={review} choice={choice} deny={setUnavailable}
            doors={{ workspace, tasks, onOpenTask }} />
        </> : <p role="status">{reviewUnavailable}</p>}
      </div>
    </ModalOverlay>
  );
}

function Discussion({ review, choice, deny, doors }: {
  doors: TaskDoors;
  review: ReviewDestination;
  choice: ReviewChoice;
  deny(value: true): void;
}) {
  const [after, setAfter] = useState(0);
  const [data, setData] = useState<NoticeThread>();
  useEffect(() => {
    let current = true;
    void review.thread(choice.thread, after).then(page => {
      if (!current) return;
      if (!page || !review.current()) return deny(true);
      setData(previous => previous && after
        ? { ...page, replies: [...previous.replies, ...page.replies] }
        : page);
    });
    return () => { current = false; };
  }, [review, choice, after, deny]);
  if (!data) return <p role="status">Loading discussion…</p>;
  return (
    <section className="review-dialog__thread kd-selectable" aria-label="Published discussion">
      <h3>{label(choice)}</h3>
      {data.quote !== null && <>
        <small>Original selection · Round {data.root.round}</small>
        <pre>{data.quote}</pre>
      </>}
      {[data.root, ...data.replies].map((post, index) => (
        <article key={post.id}>
          <small>{index ? "Reply" : "Comment"} · Round {post.round}</small>
          <p>{post.body}</p>
        </article>
      ))}
      {data.next !== null && (
        <Button size="sm" disabled={data.next === after} onClick={() => setAfter(data.next ?? 0)}>
          {data.next === after ? "Loading…" : "More replies"}
        </Button>
      )}
      <TaskLinks review={review} choice={choice} linked={data.tasks} doors={doors} deny={deny} />
    </section>
  );
}

function TaskLinks({ review, choice, doors, linked, deny }: {
  review: ReviewDestination;
  choice: ReviewChoice;
  doors: TaskDoors;
  linked: string[];
  deny(value: true): void;
}) {
  const view = useReviewTasks(doors, review, choice.thread, linked, deny);
  const [creating, setCreating] = useState(false);
  return (
    <footer>
      <h3>Linked tasks</h3>
      {view.available ? <>
        {view.linked.map((task, index) => task
          ? <Button key={task.uid} size="sm" onClick={() => view.open(task.uid)}>{task.id} · {task.title}</Button>
          : <p key={index}>Linked task unavailable</p>)}
        <div className="review-dialog__actions">
          {creating ?
            <input aria-label="Task title" className="form__input" value={view.title} disabled={view.sending}
              onChange={event => view.setTitle(event.target.value)} placeholder="New task title" /> :
            <input aria-label="Existing task" className="form__input" value={view.key} disabled={view.sending}
              onChange={event => view.setKey(event.target.value)} placeholder="task-123" />}
          {creating ?
            <Button disabled={view.sending || !view.title.trim()} onClick={() => {
              void view.create().then(() => setCreating(false));
            }}>Create and link</Button> :
            <Button disabled={view.sending || !view.canLink} onClick={() => void view.attach()}>Link task</Button>}
          <Button variant="ghost" disabled={view.sending} onClick={() => setCreating(!creating)}>
            {creating ? "Use existing task" : "New task"}
          </Button>
        </div>
        {creating && <small>Only the title is sent to Tasks. The new task starts unassigned.</small>}
        {!creating && view.key.trim() && <small>{view.candidate?.title ?? "No matching task on this board"}</small>}
        {view.issue && <p role="status">{{
          create: "Could not create the task. Check the title and try again.",
          link: "Could not confirm the link. Retry with the existing task key.",
          uncertain: "Check the board before creating another task. The save was not confirmed.",
        }[view.issue]}</p>}
      </> : <small>Task board unavailable</small>}
    </footer>
  );
}
