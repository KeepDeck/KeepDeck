import { Fragment } from "react";
import { TokenLine, useHighlight } from "@keepdeck/code-kit";
import { Markdown, type Components } from "@keepdeck/ui-kit/Markdown";
import { getRuntime } from "../runtime";

/**
 * Rendered Markdown for the file preview, by the app's one Markdown
 * component. Its links go to the default browser through the opener
 * capability. Fenced code is colored by code-kit (the fence's language name
 * is passed straight through — Shiki's alias table knows "bash" and "ts"),
 * inside the `<pre><code>` already made.
 */
export function MarkdownView({ text }: { text: string }) {
  return <Markdown text={text} className="files__md" components={components} onOpenUrl={openUrl} />;
}

const openUrl = (url: string) => void getRuntime().services.opener.openUrl(url);

const components: Components = {
  code({ className, children, node: _node, ...rest }) {
    const fence = /language-([\w+#.-]+)/.exec(className ?? "")?.[1];
    // No language- class = inline code or a bare ``` fence — as-is.
    if (!fence || typeof children !== "string") {
      return (
        <code className={className} {...rest}>
          {children}
        </code>
      );
    }
    return (
      <code className={className} {...rest}>
        {/* The fence's text ends with the closing fence's newline; rendering
            it would show a phantom empty line inside the block. */}
        <FencedCode code={children.replace(/\n$/, "")} lang={fence} />
      </code>
    );
  },
};

/** One fenced block's colored lines — progressive like the code view: plain
 * text at once, color when tokens land; an unknown fence name stays plain. */
function FencedCode({ code, lang }: { code: string; lang: string }) {
  const tokens = useHighlight(code, lang);
  if (!tokens) return <>{code}</>;
  return (
    <>
      {Array.from({ length: tokens.lineCount }, (_, index) => (
        // Lines are positional within one immutable block — index is stable.
        <Fragment key={index}>
          {index > 0 ? "\n" : null}
          <TokenLine tokens={tokens.line(index)} />
        </Fragment>
      ))}
    </>
  );
}
