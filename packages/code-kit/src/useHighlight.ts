import { useEffect, useMemo, useState } from "react";
import { acquireHighlight } from "./highlightCache";
import { canHighlight } from "./limits";
import type { HighlightedDocument } from "./packed";

interface Group {
  texts: readonly string[] | null;
  lang: string | null;
  docs: HighlightedDocument[] | null;
}

function sameTexts(a: Group["texts"], b: Group["texts"]): boolean {
  return a === b || (a !== null && b !== null &&
    a.length === b.length && a.every((text, i) => text === b[i]));
}

/** Render plain until the whole group is ready. Each side subscribes
 * independently so a change to one leaves the others' work intact. */
export function useHighlights(
  texts: readonly string[] | null,
  lang: string | null,
): HighlightedDocument[] | null {
  const [group, setGroup] = useState<Group>({ texts, lang, docs: null });
  const { texts: sources, lang: language } = group;

  useEffect(() => {
    if (!sources?.length || language === null || !sources.every(canHighlight)) return;
    const entries = sources.map((text) => acquireHighlight(text, language));
    let cancelled = false;
    Promise.all(entries.map((entry) => entry.result)).then(
      (docs) => {
        if (cancelled || !docs.every((doc) => doc !== null)) return;
        setGroup((current) => current.texts === sources && current.lang === language
          ? { ...current, docs }
          : current);
      },
      (cause: unknown) => {
        if (!cancelled) console.warn(`code-kit: highlighting ${language} failed:`, cause);
      },
    );
    return () => {
      cancelled = true;
      for (const entry of entries) entry.release();
    };
  }, [sources, language]);

  // Reset during render so stale colors never reach the screen and a failed
  // replacement cannot retain the previous result. An equivalent array keeps
  // the existing subscription, without joining and splitting its contents.
  if (language !== lang || !sameTexts(sources, texts)) {
    setGroup({ texts, lang, docs: null });
    return null;
  }
  return group.docs;
}

/** One document: `useHighlights` for a single text. */
export function useHighlight(
  text: string | null,
  lang: string | null,
): HighlightedDocument | null {
  const texts = useMemo(() => (text === null ? null : [text]), [text]);
  const docs = useHighlights(texts, lang);
  return docs?.[0] ?? null;
}
