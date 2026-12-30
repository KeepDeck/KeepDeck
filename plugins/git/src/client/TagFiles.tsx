import type { GitOperations } from "@keepdeck/plugin-api";
import { RangeFiles } from "./CommitFiles";
import type { FileNavigation } from "./FileSteps";
import type { OpenFile } from "./filePreview";
import type { GraphModel } from "./graphModel";
import type { Session } from "./session";
import { tagLabel } from "./tagComparison";

interface Props {
  git: GitOperations;
  session: Session;
  scope: string;
  version: string;
  search: NonNullable<ReturnType<GraphModel["getSnapshot"]>>;
  open: OpenFile;
  navigation?: FileNavigation;
  expired: boolean;
}

export function TagFiles({ git, session, scope, version, search, open, navigation, expired }: Props) {
  const { query, tagComparison, revision, failure } = search;
  if (query.kind !== "tagRange") return null;
  const { range, choice } = tagComparison ?? {};
  const from = range?.from;
  return (
    <section className="kdg-detail" aria-label="Tag changes">
      <header className="kdg-meta kd-selectable">
        <strong>{from && <><bdi>{tagLabel(from)}</bdi> → </>}<bdi>{tagLabel(query.to)}</bdi></strong>
        {choice && <code>{choice.left.slice(0, 10)} → {choice.right.slice(0, 10)}</code>}
      </header>
      {revision === undefined || !range ? (
        <p className="kdg-clean" role="status">{failure
          ? failure === "stale" ? "This tag comparison expired. Reopen the tag or press Esc to return to history."
            : "Couldn’t read this tag history. Press Esc to return to history."
          : "Reading tag history…"}</p>
      ) : !from ? (
        <p className="kdg-clean" role="status">
          {query.from.kind === "auto" ? "No earlier tag." : "From the beginning."} Showing all history leading to this tag.
          Choose a starting tag to compare files.
        </p>
      ) : expired ? (
        <p className="kdg-clean" role="status">This file list expired. Close the diff to reload the changes.</p>
      ) : choice && choice.left !== choice.right ? (
        <RangeFiles key={revision} git={git} session={session} scope={scope} version={version}
          choice={choice} invalidate={session.invalidate} navigation={navigation}
          open={source => { if (source.kind === "commit") open({ ...source, tagRevision: revision }); }} />
      ) : <p className="kdg-clean" role="status">No file changes</p>}
    </section>
  );
}
