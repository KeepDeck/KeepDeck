import { createContext, useContext } from "react";
import { Markdown, type Components, type MarkdownRefs } from "@keepdeck/ui-kit/Markdown";
import { taskKeysIn } from "../../presentation/tasks";
import { TaskRef } from "./TaskRef";

/** The task keys in a text. One object for good, or every text on the card
 * is parsed again (`Markdown`). */
export const TASK_REFS: MarkdownRefs = { keysIn: taskKeysIn, Ref: TaskRef };

/** A brief or a comment, drawn as Markdown on the card's own scale. */
export function TaskText({ text, className, onOpenUrl }: { text: string; className: string; onOpenUrl(url: string): void }) {
  return <Markdown text={text} className={`tasks__text ${className} kd-selectable`} components={TASK_TEXT_PARTS} refs={TASK_REFS} onOpenUrl={onOpenUrl} />;
}

const InLink = createContext(false);

/** What the card draws its own way: an image is a link to it, by its words
 * or else its address. The text is an agent's, and opening a task must not
 * fetch what it names. Inside a link (a badge) the words are enough: the
 * link they stand in is the one that opens. */
export const TASK_TEXT_PARTS = {
  a({ href, title, children }) {
    return (
      <a href={href} title={title}>
        <InLink value>{children}</InLink>
      </a>
    );
  },
  img: function ImageLink({ src, alt }) {
    const inLink = useContext(InLink);
    const words = alt || src;
    return inLink ? <>{words}</> : <a href={src}>{words}</a>;
  },
} satisfies Components;
