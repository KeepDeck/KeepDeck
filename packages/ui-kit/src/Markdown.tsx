import { memo, type MouseEvent } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

export type { Components } from "react-markdown";

export interface MarkdownProps {
  text: string;
  /** A link was followed: an http(s) address, and no other. */
  onOpenUrl(url: string): void;
  /** What this surface draws its own way. The same object every time, or
   * each render of the caller draws the text again. */
  components?: Components;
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
 *   The rule stands on the whole text, so an override's link is under it too.
 *
 * It brings no styles: each surface has a scale of its own, by `className`.
 * Parsing a long text takes milliseconds, so it is `memo`: a surface that
 * renders on every keystroke draws the same text once.
 */
export const Markdown = memo(function Markdown({ text, onOpenUrl, components, className }: MarkdownProps) {
  const follow = (event: MouseEvent<HTMLElement>) => {
    const link = event.target instanceof Element ? event.target.closest("a") : null;
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute("href") ?? "";
    if (/^https?:\/\//i.test(href)) onOpenUrl(href);
  };
  return (
    <div className={className} onClick={follow}>
      <ReactMarkdown remarkPlugins={PLUGINS} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
});

/** Tables, task lists, strikethrough and bare addresses. */
const PLUGINS = [remarkGfm];
