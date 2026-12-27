import { errorMessage } from "@keepdeck/plugin-api";
import { useEffect, useRef, useState } from "react";
import { log } from "../../ipc/log";

/**
 * What the board says of text as it is typed: how long it is as it would be
 * kept, or a label as the board would keep it, and what it would be refused
 * for. It is asked at each change of the text. The keystroke never waits on
 * the answer, and only the answer for the text typed last is kept: one
 * that comes after the text changed again is let go. Null until the first
 * answer comes.
 */
export function useMeasure<T>(text: string, measure: (text: string) => Promise<T>, enabled = true): T | null {
  const [measured, setMeasured] = useState<T | null>(null);
  // The board's door as the caller hands it, which may be a new function
  // each render: the text alone says when to ask again. Taken once a render
  // is committed, before the ask below runs, so a render never kept leaves
  // no door behind.
  const door = useRef(measure);
  useEffect(() => {
    door.current = measure;
  });
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    door.current(text).then(
      (value) => {
        if (current) setMeasured(value);
      },
      (error: unknown) => {
        log.warn("web:tasks", `the text was not measured — ${errorMessage(error)}`);
      },
    );
    return () => {
      current = false;
    };
  }, [text, enabled]);
  return measured;
}
