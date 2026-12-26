import type { HandInWords } from "../../presentation/tasks";
import { MomentText } from "./MomentText";

/** Who handed the task in, when, and what came of it; the comment that went
 * with it is a door to it. */
export function HandInLine({ words, onShowComment }: { words: HandInWords; onShowComment(n: number): void }) {
  const { by, comment, at, then } = words;
  return (
    <>
      {by}
      {comment && (
        <>
          ,{" "}
          <button type="button" className="tasks__link tasks__hand-in-comment" onClick={() => onShowComment(comment.n)}>
            {comment.words}
          </button>
        </>
      )}{" "}
      · <MomentText moment={at} />
      {then && ` · ${then}`}
    </>
  );
}
