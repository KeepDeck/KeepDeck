import { Markdown, type MarkdownRefs } from "@keepdeck/ui-kit/Markdown";
import { taskKeysIn } from "../../presentation/tasks";
import { TaskRef } from "./TaskRef";

/** The task keys in a text. One object for good, or every text on the card
 * is parsed again (`Markdown`). */
export const TASK_REFS: MarkdownRefs = { keysIn: taskKeysIn, Ref: TaskRef };

/** A brief or a comment, drawn as Markdown on the card's own scale. */
export function TaskText({ text, className, onOpenUrl, onCopyCode }: {
  text: string;
  className: string;
  onOpenUrl(url: string): void;
  onCopyCode?(text: string): Promise<void>;
}) {
  return <Markdown text={text} className={`tasks__text ${className} kd-selectable`} mode="message" refs={TASK_REFS} onOpenUrl={onOpenUrl} onCopyCode={onCopyCode} />;
}
