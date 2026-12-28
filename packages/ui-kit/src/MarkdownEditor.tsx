import { useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { Button } from "./Button";
import { DraftPreview } from "./MarkdownCode";
import { composes } from "./composing";
import { noAutoCorrect } from "./inputProps";

interface Props {
  field: RefObject<HTMLTextAreaElement | null>;
  value: string;
  onChange(text: string): void;
  label: string;
  placeholder?: string;
  describedBy?: string;
  className?: string;
  /** Render the same links, code and references as the published message. */
  preview: ReactNode;
}

/** Choose a delimiter longer than any run in the selection. Inline Markdown
 * consumes one space from both ends of a padded span and folds line breaks,
 * so keep multiline selections in a fence. */
function wrap(text: string, from: number, to: number, block: boolean, language: string) {
  const before = text.slice(0, from);
  const selected = text.slice(from, to);
  const after = text.slice(to);
  let length = block ? 3 : 1;
  for (const run of selected.matchAll(/`+/g)) length = Math.max(length, run[0].length + 1);
  const ticks = "`".repeat(length);
  let open: string;
  let close: string;
  if (block) {
    open = (before && !before.endsWith("\n") ? "\n" : "") + ticks + language + "\n";
    close = "\n" + ticks + (after && !after.startsWith("\n") ? "\n" : "");
  } else {
    const pad = selected.startsWith("`") || selected.endsWith("`") ||
      (selected.startsWith(" ") && selected.endsWith(" ") && /[^ ]/.test(selected)) ? " " : "";
    open = (before.endsWith("`") || before.endsWith("\\") ? " " : "") + ticks + pad;
    close = pad + ticks + (after.startsWith("`") ? " " : "");
  }
  return { text: before + open + selected + close + after, start: from + open.length, end: to + open.length };
}

/** The caller owns the draft and send. Keep the textarea mounted while
 * previewing so the browser retains its selection and composition. */
export function MarkdownEditor({ field, value, onChange, label, placeholder, describedBy, className, preview }: Props) {
  const [language, setLanguage] = useState("");
  const languageHint = useId();
  const [previewing, setPreviewing] = useState(false);
  const [composing, setComposing] = useState(false);
  const selection = useRef<{ start: number; end: number; direction: HTMLTextAreaElement["selectionDirection"] } | null>(null);
  const lang = language.trim();
  const valid = /^[\w.+#-]*$/.test(lang);

  useLayoutEffect(() => {
    const next = selection.current;
    selection.current = null;
    if (!field.current || !next) return;
    field.current.focus();
    field.current.setSelectionRange(next.start, next.end, next.direction);
  }, [value, field]);

  function insert(block: boolean) {
    const input = field.current;
    if (!input || composing) return;
    const { selectionStart: from, selectionEnd: to, selectionDirection: direction } = input;
    const fence = block || value.slice(from, to).includes("\n");
    const { text, start, end } = wrap(value, from, to, fence, valid ? lang : "");
    selection.current = { start, end, direction };
    onChange(text);
  }

  return (
    <>
      <textarea
        ref={field}
        rows={1}
        className={className}
        placeholder={placeholder}
        aria-label={label}
        aria-describedby={describedBy}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onCompositionStart={() => setComposing(true)}
        onCompositionEnd={() => setComposing(false)}
        onKeyDown={(event) => {
          if (composing || composes(event.nativeEvent) || event.altKey || event.ctrlKey || !event.metaKey ||
              (event.code !== "KeyE" && event.key.toLowerCase() !== "e")) return;
          event.preventDefault();
          if (!event.repeat) insert(event.shiftKey);
        }}
      />
      <div className="kd-md-tools" role="group" aria-label="Markdown">
        <Button size="sm" variant="ghost" title="Inline code (⌘E)" label="Inline code" disabled={composing} onClick={() => insert(false)}>
          Inline code
        </Button>
        <Button size="sm" variant="ghost" title="Code block (⇧⌘E)" label="Code block" disabled={composing} onClick={() => insert(true)}>
          Code block
        </Button>
        <input
          {...noAutoCorrect}
          className="kd-md-language"
          aria-label="Code language"
          placeholder="Language"
          title="Optional language, e.g. ts or rust"
          aria-invalid={!valid}
          aria-describedby={valid ? undefined : languageHint}
          value={language}
          onChange={(event) => setLanguage(event.target.value)}
        />
        <Button size="sm" variant={previewing ? "secondary" : "ghost"} expanded={previewing} onClick={() => setPreviewing(!previewing)}>
          Preview
        </Button>
      </div>
      {!valid && <span id={languageHint} role="status">Invalid language. Code blocks will omit the language.</span>}
      {previewing && (
        <div className="kd-md-rendered" role="region" aria-label="Preview">
          <DraftPreview value>{preview}</DraftPreview>
        </div>
      )}
    </>
  );
}
