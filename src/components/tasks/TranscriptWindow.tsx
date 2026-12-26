import { useMemo, useRef, useState } from "react";
import type { TaskSessionReads } from "../../app/tasks/useTaskSessions";
import type { BoundSessionRow } from "../../domain/journal";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { useEscape } from "../../ui/useEscape";
import { SessionViewer } from "../history/browser/SessionViewer";
import { viewerTargetOf } from "../history/browser/useSessionOpening";

interface TranscriptWindowProps {
  row: BoundSessionRow;
  transcript: TaskSessionReads["index"]["transcript"];
  /** What the way out leads back to. */
  back: string;
  onClose(): void;
}

/** A session's transcript over the Tasks dialog, to be read: nothing is
 * resumed or forked from here. */
export function TranscriptWindow({ row, transcript, back, onClose }: TranscriptWindowProps) {
  const surface = useRef<HTMLDivElement>(null);
  // One opening for the window's life: the viewer reads anew by its identity.
  const [target] = useState(() => viewerTargetOf(row));
  const viewSeq = useRef(0);
  const api = useMemo(() => ({ transcript }), [transcript]);
  useEscape(onClose, true, surface);
  return (
    <ModalOverlay>
      <div ref={surface} className="tasks__transcript">
        <SessionViewer target={target} api={api} viewSeq={viewSeq} back={back} onClose={onClose} />
      </div>
    </ModalOverlay>
  );
}
