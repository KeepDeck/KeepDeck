import { createContext, Fragment, useContext, useEffect, useState, type ReactNode } from "react";
import type { Components } from "react-markdown";
import { TokenLine, useHighlight } from "@keepdeck/code-kit";
import { Button } from "./Button";
import { CheckIcon, CopyIcon } from "./icons";

export type CopyCode = (text: string) => Promise<void>;
export const CodeClipboard = createContext<CopyCode | undefined>(undefined);
export const InLink = createContext(false);
/** The preview stays mounted for edits to a single draft. Other snapshots
 * start folded when their content changes. */
export const DraftPreview = createContext(false);
/** A virtualized surface can retain its choice when a message scrolls out
 * of the mounted range. Document code blocks keep their own controls. */
export const MessageDisclosure = createContext<{ open: boolean; toggle(): void } | null>(null);
const Expanded = createContext(false);

/** Bound the initial work of both a long single line and a many-line log.
 * The child stays unmounted until requested. Messages defer Markdown itself,
 * documents defer just the highlighting of each large example. */
export function FoldLongText({ text, message, children }: { text: string; message?: boolean; children: ReactNode }) {
  const preview = useContext(DraftPreview);
  if (useContext(Expanded) || !isLong(text)) return children;
  return (
    <Disclosure key={preview && message ? undefined : text} message={message} text={text}>
      {children}
    </Disclosure>
  );
}

function isLong(text: string): boolean {
  if (text.length > 16 * 1024) return true;
  let lines = 1;
  for (let at = text.indexOf("\n"); at !== -1; at = text.indexOf("\n", at + 1)) {
    if (++lines > 200) return true;
  }
  return false;
}

function Disclosure({ text, message, children }: { text: string; message?: boolean; children: ReactNode }) {
  const disclosure = useContext(MessageDisclosure);
  const [local, setLocal] = useState(false);
  const control = message ? disclosure : null;
  const open = control?.open ?? local;
  return (
    <>
      <Button size="sm" expanded={open} onClick={control?.toggle ?? (() => setLocal(!local))} className="kd-inert">
        {open ? "Collapse" : "Show full"} {message ? "message" : "code"}
      </Button>
      {open ? <Expanded value>{children}</Expanded> : <pre className="kd-md-preview">{text.slice(0, 360).split("\n", 4).join("\n")}…</pre>}
    </>
  );
}

function Copy({ text }: { text: string }) {
  const copy = useContext(CodeClipboard);
  const [status, setStatus] = useState<"Copy code" | "Copied" | "Copy failed">("Copy code");
  useEffect(() => {
    if (status === "Copy code") return;
    const id = setTimeout(() => setStatus("Copy code"), 2000);
    return () => clearTimeout(id);
  }, [status]);
  if (!copy) return null;
  const write = async () => {
    try {
      await copy(text);
      setStatus("Copied");
    } catch {
      setStatus("Copy failed");
    }
  };
  return (
    <Button variant="ghost" size="sm" className="kd-md-copy kd-inert" title={status} onClick={() => void write()}>
      {status === "Copied" ? <CheckIcon /> : status === "Copy failed" ? "!" : <CopyIcon />}
    </Button>
  );
}

function Colored({ text, language }: { text: string; language: string | null }) {
  const tokens = useHighlight(text, language);
  if (!tokens) return text;
  const breaks = text.includes("\r") ? text.match(/\r?\n/g) : null;
  return Array.from({ length: tokens.lineCount }, (_, index) => {
    const line = tokens.line(index);
    return (
      <Fragment key={index}>
        {index > 0 && (breaks?.[index - 1] ?? "\n")}
        {line.length > 0 && <TokenLine tokens={line} />}
      </Fragment>
    );
  });
}

export const CODE_COMPONENTS = {
  code: function Inline({ children }) {
    const linked = useContext(InLink);
    return (
      <>
        <code>{children}</code>
        {!linked && typeof children === "string" && <Copy key={children} text={children} />}
      </>
    );
  },
  pre({ node, children }) {
    // Read the parsed code node before inline rendering can add any controls.
    // Markdown removes quote/list prefixes and adds one synthetic final LF.
    const code = node?.children[0];
    if (code?.type !== "element" || code.tagName !== "code") return <pre>{children}</pre>;
    const raw = code.children[0];
    const text = raw?.type === "text" ? raw.value.replace(/\n$/, "") : "";
    const names = code.properties.className;
    const fence = Array.isArray(names) ? names.find((name) => String(name).startsWith("language-")) : null;
    const language = typeof fence === "string" ? fence.slice("language-".length) : null;
    return (
      <div className="kd-md-block">
        <div className="kd-md-bar kd-inert">
          <span>{language || "Code"}</span>
          <Copy key={text} text={text} />
        </div>
        <FoldLongText text={text}>
          <pre><code className={language ? "language-" + language : undefined}>
            <Colored text={text} language={language?.toLowerCase() ?? null} />
          </code></pre>
        </FoldLongText>
      </div>
    );
  },
} satisfies Components;
