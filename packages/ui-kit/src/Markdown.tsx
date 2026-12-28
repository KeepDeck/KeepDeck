import { memo, useContext, type ComponentType, type MouseEvent } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { documentImages } from "./markdownImages";
import { cutRefs, REF_ELEMENT, type FoundRef } from "./markdownRefs";
import { CODE_COMPONENTS, CodeClipboard, FoldLongText, InLink, type CopyCode } from "./MarkdownCode";

export type { Components } from "react-markdown";
export { MessageDisclosure } from "./MarkdownCode";

/** Words of a text that name something the surface knows: what finds them,
 * and what draws one. Code and links are left as they are. */
export interface MarkdownRefs {
  keysIn(text: string): FoundRef[];
  Ref: ComponentType<{ refKey: string }>;
}

export interface MarkdownProps {
  text: string;
  /** Messages keep images inert until the reader opens a link. Documents
   * keep their usual image rendering. */
  mode?: "document" | "message";
  /** Interactive code blocks write through the surface's native clipboard. */
  onCopyCode?: CopyCode;
  /** A link was followed: an http(s) address, and no other. */
  onOpenUrl(url: string): void;
  /** What this surface draws its own way. The same object every time, or
   * each render of the caller draws the text again. */
  components?: Components;
  /** Opt a document into the restricted image and centered block syntax.
   * Its renderer decides which sources can be loaded. */
  documentImage?: Components["img"];
  /** The same object every time too: what a reference shows of the moment
   * reaches `Ref` by a context of the surface's. */
  refs?: MarkdownRefs;
  className?: string;
}

/**
 * Markdown as the app draws it: a file's preview, the release notes, a
 * task's brief and comments. The text is nobody's to trust — a README just
 * cloned, notes fetched unsigned, a comment an agent wrote — and it is drawn
 * inside the privileged webview:
 * - raw HTML stays text outside the opt-in document image grammar;
 * - a link never navigates the webview, which holds the deck and not this
 *   document: an http(s) one is handed to the caller, any other does nothing.
 *   The rule stands on the whole text, so an override's link is under it
 *   too, and so is a press of the middle button, which WebKit follows as well.
 *
 * It brings no styles: each surface has a scale of its own, by `className`.
 * Parsing a long text takes milliseconds, so it is `memo`: a surface that
 * renders on every keystroke draws the same text once.
 */
export const Markdown = memo(function Markdown({ text, mode = "document", onOpenUrl, onCopyCode, components, documentImage, refs, className }: MarkdownProps) {
  const follow = (event: MouseEvent<HTMLElement>) => {
    const link = event.target instanceof Element ? event.target.closest("a") : null;
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute("href") ?? "";
    // The right button comes here too; it asks for a menu, not for the page.
    if (event.button !== RIGHT_BUTTON && /^https?:\/\//i.test(href)) onOpenUrl(href);
  };
  const image = mode === "document" && documentImage;
  const parts = {
    ...(onCopyCode && CODE_COMPONENTS),
    ...components,
    ...(image && { img: image }),
    ...((onCopyCode || mode === "message") && { a: Link }),
    ...(mode === "message" && { img: ImageLink }),
    ...(refs && { [REF_ELEMENT]: refs.Ref }),
  };
  const body = (
    <ReactMarkdown remarkPlugins={image ? IMAGE_PLUGINS : PLUGINS} rehypePlugins={refs && [[cutRefs, refs.keysIn]]} components={parts}>
      {text}
    </ReactMarkdown>
  );
  return (
    <div className={className} onClick={follow} onAuxClick={follow}>
      <CodeClipboard value={onCopyCode}>
        {mode === "message" && onCopyCode ? <FoldLongText message text={text}>{body}</FoldLongText> : body}
      </CodeClipboard>
    </div>
  );
});

const RIGHT_BUTTON = 2;

/** Tables, task lists, strikethrough and bare addresses. */
const PLUGINS = [remarkGfm];
const IMAGE_PLUGINS = [...PLUGINS, documentImages];

const Link: Components["a"] = ({ node: _node, ...props }) => (
  <InLink value><a {...props} /></InLink>
);

/** Opening a message must not fetch an image. Show its description or
 * address as a link. A badge inside a link uses that link's destination,
 * even when emphasis or other markup separates the two. */
const ImageLink: Components["img"] = ({ src, alt }) => {
  const inLink = useContext(InLink);
  const words = alt || src;
  return inLink ? <>{words}</> : <a href={src}>{words}</a>;
};
