import type { PaneSnapshot, ReviewDraft } from "@keepdeck/plugin-api";
import { Button, Checkbox, Dropdown } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import { authorName, publicReviewOptions } from "./ReviewPanel";
import {
  ConfirmDraftDiscard, InputStorageStatus, originalDraftLabel, reviewInputLabel, reviewLineLabel, type CopyReviewText,
} from "./BranchReviewNotes";
import type { BranchReviewFiles, ReviewFile } from "./branchReviewFiles";
import {
  privateRounds, sameRound, selectedVersions, type BranchInput, type BranchReviewModel, type TransferSource,
} from "./branchReviewModel";

type Listing = ReturnType<BranchReviewFiles["getSnapshot"]>;
type Props = {
  files: ReviewFile[];
  listing: Listing;
  viewed: ReadonlySet<string>;
  active?: string;
  filter: string;
  setFilter(value: string): void;
  hideViewed: boolean;
  hide(value: boolean): void;
  open(file: ReviewFile): void;
  drafts: boolean;
  setDrafts(value: boolean): void;
  model: BranchReviewModel;
  inputs: readonly BranchInput[];
  comparison: string;
  copy: CopyReviewText;
  openInput(input: BranchInput): void;
  openDraft(draft: ReviewDraft): void;
  beginTransfer(source: TransferSource): void;
  panes: PaneSnapshot[];
};

const fileKey = (file: ReviewFile) => file.key;
const initialStatus = { pending: "Pending", stopped: "Agent stopped", refused: "Declined", delivered: "Delivered" };

export function FileStats({ counts }: { counts?: { added: number; removed: number } }) {
  return counts && <span className="kdg-stream-stats"><span>+{counts.added}</span> <span>−{counts.removed}</span></span>;
}

export function BranchReviewSidebar({
  files, listing, viewed, active, filter, setFilter, hideViewed, hide, open, drafts, setDrafts, model, inputs,
  comparison, copy, openInput, openDraft, beginTransfer, panes,
}: Props) {
  const state = model.getSnapshot();
  const here = inputs.filter(input => input.comparison === comparison && model.canOpen(input));
  const old = inputs.filter(input => !here.includes(input));
  const saved = state.drafts.filter(item => item.message.reviewUid !== state.current?.reviewUid ||
    item.round >= state.current.number);
  const rounds = privateRounds(state);
  const originalSnapshot = !!state.publication && state.publication.snapshot === state.snapshot;
  const options = [
    { value: "", label: "New review" },
    ...[...rounds.values()].map(({ reviewUid, number }, i) => ({
      value: reviewUid, label: `Private review ${i + 1} · Round ${number}`,
    })),
    ...publicReviewOptions(state.catalog),
  ];
  const chosen = selectedVersions(state, inputs).length;
  const title = (draft: ReviewDraft) => {
    if (draft.isReply) return state.threads.some(item => item.root.revision.threadId === draft.threadId)
      ? "Open reply discussion" : undefined;
    const location = model.location(draft);
    const file = listing.files.find(item => item.key === location?.file);
    return file && location ? file.path + " · " + reviewLineLabel(location) : undefined;
  };

  return <>
    <div className="kdg-stream-side-bar">
      <Button size="sm" pressed={!drafts} onClick={() => setDrafts(false)}>Files · {listing.files.length}</Button>
      <Button size="sm" pressed={drafts} onClick={() => setDrafts(true)}>
        Drafts · {saved.length + state.past.length + inputs.length}
      </Button>
    </div>
    {!drafts ? <>
      <div className="kdg-stream-filter">
        <input aria-label="Filter changed files" placeholder="Filter files" value={filter}
          onChange={event => setFilter(event.target.value)} />
        <label><Checkbox checked={hideViewed} onChange={() => hide(!hideViewed)} /> Hide viewed</label>
      </div>
      {files.length ? <FixedList className="kdg-stream-file-list" ariaLabel="Changed files"
        items={{ length: files.length, at: index => files[index] }} itemKey={fileKey}
        rowHeight={28} revealIndex={files.findIndex(file => file.key === active)}
        render={(file, _index, tabIndex) => <button type="button" className="kdg-stream-file-link"
          title={file.path} aria-current={file.key === active ? "location" : undefined} tabIndex={tabIndex}
          onClick={() => open(file)}>
          <span className="kdg-stream-file-status" aria-label={file.change.kind}>{file.change.kind[0].toUpperCase()}</span>
          <bdi dir="ltr">{file.path}</bdi>
          {viewed.has(file.key) && <span aria-label="Viewed">✓</span>}
          <FileStats counts={listing.counts.get(file.key)} />
        </button>} /> : <p>{listing.complete ? "No matching files." : "Reading file names…"}</p>}
    </> : <div className="kdg-stream-drafts">
      <Dropdown ariaLabel="Review" size="sm" disabled={state.loading || !!state.publication}
        value={options.some(option => option.value === state.current?.reviewUid) ? state.current?.reviewUid ?? "" : ""}
        options={options} onChange={id => {
          const picked = state.catalog.find(item => item.current.reviewUid === id);
          void model.select(picked?.current ?? rounds.get(id));
        }} />
      <div className="kdg-review-row">
        <Button size="sm" disabled={state.loading} onClick={() => void model.refresh()}>Refresh</Button>
        {state.earlier && <Button size="sm" disabled={state.loading} onClick={() => void model.earlier()}>Earlier reviews</Button>}
      </div>
      {!!here.length && <section aria-label="Unsaved inputs">
        <strong>Unsaved</strong>
        <p>Save an input to include it in a publication.</p>
        {here.map(input => {
          const file = input.location && listing.files.find(item => item.key === input.location?.file);
          const linked = file || input.threadId;
          return <div key={input.id} className="kdg-stream-draft-item">
            <Button size="sm" variant="ghost" disabled={!linked || state.loading || !!state.publication || input.storage === "discarding"}
              onClick={() => openInput(input)} title={input.path}>
              <bdi dir="ltr">{input.path}</bdi> · {reviewInputLabel(input)}
            </Button>
            {input.restored && <span>Recovered</span>}
            <InputStorageStatus input={input} model={model} />
            <Button size="sm" variant="ghost" disabled={!input.body} onClick={() => void copy(input.body)}>Copy text</Button>
            <Button size="sm" variant="ghost" disabled={state.loading || model.pendingDraft(input.id) || input.storage === "discarding"}
              onClick={() => void model.discard(input)}>Discard input</Button>
          </div>;
        })}
      </section>}
      {!!old.length && <details>
        <summary>Unsaved from another snapshot or round · {old.length}</summary>
        {old.map(input => <div key={input.id} className="kdg-stream-draft-item">
          <span>{input.round && `Round ${input.round.number} · `}<bdi dir="ltr">{input.path}</bdi> · {reviewInputLabel(input)}{input.restored && " · Recovered"}</span>
          {input.body && <span className="kdg-stream-draft-excerpt">{input.body}</span>}
          {input.quote && <details className="kdg-quote"><summary>Original selection</summary>
            <pre className="kd-selectable">{input.quote}</pre>
          </details>}
          <InputStorageStatus input={input} model={model} />
          {model.canTransfer({ kind: "input", input }) && <Button size="sm" variant="ghost"
            onClick={() => beginTransfer({ kind: "input", input })}>Choose destination</Button>}
          <Button size="sm" variant="ghost" disabled={!input.body} onClick={() => void copy(input.body)}>Copy text</Button>
          <Button size="sm" variant="ghost" disabled={state.loading || model.pendingDraft(input.id) || input.storage === "discarding"}
            onClick={() => void model.discard(input)}>Discard input</Button>
        </div>)}
      </details>}
      {!!state.past.length && <section aria-label="Saved drafts from earlier rounds">
        <strong>Saved drafts from earlier rounds</strong>
        {state.past.map(draft => <div key={draft.message.messageId} className="kdg-stream-draft-item">
          <span>Round {draft.round} · <bdi dir="ltr">{originalDraftLabel(draft)}</bdi></span>
          <div className="kd-selectable">{draft.body}</div>
          {draft.anchor && <details className="kdg-quote"><summary>Original selection</summary>
            <pre className="kd-selectable">{draft.anchor.quote}</pre>
          </details>}
          <Button size="sm" variant="ghost" onClick={() => void copy(draft.body)}>Copy text</Button>
          {model.canTransfer({ kind: "saved", draft }) && <Button size="sm" variant="ghost"
            onClick={() => beginTransfer({ kind: "saved", draft })}>Choose destination</Button>}
          <ConfirmDraftDiscard key={draft.version} item={draft} model={model} disabled={state.loading || !!state.publication ||
            inputs.some(input => input.edit?.message.messageId === draft.message.messageId)} />
        </div>)}
        {state.earlierDrafts && <Button size="sm" disabled={state.loading}
          onClick={() => void model.morePastDrafts()}>Load drafts from earlier rounds</Button>}
      </section>}
      <section aria-label="Saved drafts">
        <strong>Saved drafts</strong>
        {!saved.length && <p>No saved drafts for this comparison.</p>}
        {saved.map(draft => {
          const id = draft.message.messageId;
          const linked = title(draft);
          const editing = inputs.some(input => input.edit?.message.messageId === id);
          const selected = state.selected.get(id) === draft.version;
          const inRound = sameRound(state.current, { reviewUid: draft.message.reviewUid, number: draft.round });
          return <div key={id} className="kdg-stream-draft-item">
            <label>
              <Checkbox checked={!editing && selected} disabled={state.loading || !!state.publication || !!state.inputFailure || editing || !inRound}
                onChange={() => model.toggle(draft)} /> Include in publication
            </label>
            <Button size="sm" variant="ghost" disabled={!linked || state.loading || !!state.publication}
              onClick={() => openDraft(draft)} title={linked}>
              <bdi dir="ltr">{linked ?? (draft.isReply ? "Reply draft" : "Location unavailable")}</bdi>
            </Button>
            <span className="kdg-stream-draft-excerpt" title={draft.body}>{draft.body}</span>
            <ConfirmDraftDiscard key={draft.version} item={draft} model={model} disabled={state.loading || !!state.publication || editing} />
            {editing && <span>Unsaved edit · Excluded from publication</span>}
            {!editing && state.selected.has(id) && !selected && <span>Version changed · Select it again to publish</span>}
          </div>;
        })}
        {state.older && <Button size="sm" disabled={state.loading} onClick={() => void model.older()}>Load older drafts</Button>}
      </section>
      {!!state.seats.length && <fieldset className="kdg-stream-notify" disabled={state.loading || !!state.publication}>
        <legend>Notify</legend>
        {state.seats.map(({ assignmentUuid }) => <label key={assignmentUuid}>
          <Checkbox checked={state.recipients.includes(assignmentUuid)} onChange={() => model.notify(assignmentUuid)} />
          {authorName({ kind: "agent", assignmentUuid }, state.seats, panes)}
        </label>)}
      </fieldset>}
      {state.publication && state.snapshot && !originalSnapshot && <p role="status">Reopen the original snapshot to retry this publication.</p>}
      <div className="kdg-review-row">
        <Button size="sm" variant="primary" disabled={state.loading ||
          (state.publication ? !model.canRetryPublication() : !model.canWrite() || !chosen)}
          onClick={() => void model.publish()}>{state.publication ? "Retry publication" : `Publish selected (${chosen})`}</Button>
        {state.receiptId && <Button size="sm" disabled={state.loading} onClick={() => void model.checkDelivery()}>Check delivery</Button>}
      </div>
      {state.receipts?.map(row => <span key={row.recipient.kind === "user" ? "user" : row.recipient.assignmentUuid}>
        {authorName(row.recipient, state.seats, panes)} · {initialStatus[row.status]}
      </span>)}
    </div>}
  </>;
}
