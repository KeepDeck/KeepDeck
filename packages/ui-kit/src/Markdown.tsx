import { createContext, memo, useContext, type ComponentType, type MouseEvent } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { cutRefs, REF_ELEMENT, type FoundRef } from "./markdownRefs";

export type { Components } from "react-markdown";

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
  /** A link was followed: an http(s) address, and no other. */
  onOpenUrl(url: string): void;
  /** What this surface draws its own way. The same object every time, or
   * each render of the caller draws the text again. */
  components?: Components;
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
 * - raw HTML is shown as the text it is (no rehype-raw here, deliberately);
 * - a link never navigates the webview, which holds the deck and not this
 *   document: an http(s) one is handed to the caller, any other does nothing.
 *   The rule stands on the whole text, so an override's link is under it
 *   too, and so is a press of the middle button, which WebKit follows as well.
 *
 * It brings no styles: each surface has a scale of its own, by `className`.
 * Parsing a long text takes milliseconds, so it is `memo`: a surface that
 * renders on every keystroke draws the same text once.
 */
export const Markdown = memo(function Markdown({ text, mode = "document", onOpenUrl, components, refs, className }: MarkdownProps) {
  const follow = (event: MouseEvent<HTMLElement>) => {
    const link = event.target instanceof Element ? event.target.closest("a") : null;
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute("href") ?? "";
    // The right button comes here too; it asks for a menu, not for the page.
    if (event.button !== RIGHT_BUTTON && /^https?:\/\//i.test(href)) onOpenUrl(href);
  };
  const parts = {
    ...components,
    ...(mode === "message" && MESSAGE_COMPONENTS),
    ...(refs && { [REF_ELEMENT]: refs.Ref }),
  };
  return (
    <div className={className} onClick={follow} onAuxClick={follow}>
      <ReactMarkdown remarkPlugins={PLUGINS} rehypePlugins={refs && [[cutRefs, refs.keysIn]]} components={parts}>
        {text}
      </ReactMarkdown>
    </div>
  );
});

const RIGHT_BUTTON = 2;

/** Tables, task lists, strikethrough and bare addresses. */
const PLUGINS = [remarkGfm];

const InLink = createContext(false);

/** Opening a message must not fetch an image. Show its description or
 * address as a link. A badge inside a link uses that link's destination,
 * even when emphasis or other markup separates the two. */
const MESSAGE_COMPONENTS = {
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
