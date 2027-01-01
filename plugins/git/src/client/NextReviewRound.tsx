import { useLayoutEffect, useRef, useState } from "react";
import type { GitReviewAction, GitReviewAnswer, GitReviewFailure, ReviewProvenance, ReviewRound, ReviewRoundPreview } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { gitName } from "./names";
import { reviewErrors } from "./reviewMessages";

export type RoundAction = Extract<GitReviewAction, { kind: "previewRound" | "confirmRound" }>;

type Props = {
  snapshot: string;
  current: ReviewRound;
  request(snapshot: string, action: RoundAction): Promise<GitReviewAnswer>;
  requestVersion?: string;
  disabled?: boolean;
  onPresented(current: ReviewRound): void;
  onNewReview(): void;
};

const kindLabels: Record<ReviewProvenance["kind"], string> = {
  branch: "Branch changes",
  direct: "Commit range",
  mergeBase: "Merge-base comparison",
  commit: "Commit changes",
  staged: "Staged changes",
  working: "Working changes",
  againstWorking: "Commit and working tree",
  againstWorkingWithUntracked: "Commit and working tree with untracked files",
};
const reasons: Record<ReviewRoundPreview["change"], string> = {
  unchanged: "The current round already covers this snapshot.",
  continue: "Present this comparison to continue the review.",
  baseChanged: "The comparison base changed. Choose whether to continue this review with the proposed range.",
  historyChanged: "The previous tip is outside the proposed history. Choose whether to continue this review with the proposed range.",
  baseAndHistoryChanged: "The comparison base changed and the previous tip is outside the proposed history.",
  separate: "Start a new review for this comparison.",
};

function Range({ label, inputs }: { label: string; inputs: ReviewProvenance | null }) {
  if (!inputs) return <div><strong>{label}</strong> · Comparison unavailable</div>;
  const { kind, branch, before, after, base } = inputs;
  const left = kind === "working" ? "Index" : before ?? "Empty tree";
  const right = kind === "staged" ? "Index" : kind === "working" || kind.startsWith("againstWorking")
    ? "Working tree" : after;
  return <div>
    <strong>{label}</strong> · {kindLabels[kind]} {branch && <bdi>{gitName({ bytes: branch })}</bdi>}
    <div><code>{left}</code> → <code>{right}</code></div>
    {kind === "working" && before && <div>HEAD <code>{before}</code></div>}
    {base && <div>Base {base.reference && <bdi>{gitName({ bytes: base.reference })} </bdi>}<code>{base.oid}</code></div>}
  </div>;
}

export function NextReviewRound(props: Props) {
  const { current, snapshot } = props;
  return <RoundChoice key={JSON.stringify([current.reviewUid, current.number, snapshot])} {...props} />;
}

function RoundChoice({ current, snapshot, request, requestVersion, disabled, onPresented, onNewReview }: Props) {
  const [preview, setPreview] = useState<ReviewRoundPreview>();
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<GitReviewFailure>();
  const key = useRef<string>(undefined);
  const active = useRef<object>(undefined);
  useLayoutEffect(() => {
    active.current = {};
    setPending(false);
    return () => { active.current = undefined; };
  }, [requestVersion]);

  async function send(action: RoundAction) {
    if (pending || disabled) return;
    const generation = active.current;
    setPending(true);
    setFailure(undefined);
    const result = await request(snapshot, action).catch(() => ({ ok: false, error: "unavailable" } as const));
    if (active.current !== generation) return;
    setPending(false);
    if (!result.ok || result.snapshot !== snapshot) {
      const error = result.ok ? "conflict" : result.error;
      if (error === "conflict") setPreview(undefined);
      setFailure(error);
      return;
    }
    if (action.kind === "previewRound" && result.result.kind === "roundPreview") {
      setPreview(result.result.preview);
    } else if (action.kind === "confirmRound" && result.result.kind === "round") {
      onPresented(result.result.current);
    } else {
      setFailure("unavailable");
    }
  }

  const needsChoice = preview?.change === "baseChanged" || preview?.change === "historyChanged" || preview?.change === "baseAndHistoryChanged";
  const canPresent = preview?.change === "continue" || needsChoice;
  const locked = disabled || pending;
  return <div className="kdg-next-round">
    {failure && <div role="alert">{reviewErrors[failure]}</div>}
    {preview ? <>
      <Range label={`Current round ${current.number}`} inputs={preview.previous} />
      <Range label="Proposed comparison" inputs={preview.proposed} />
      <div>{reasons[preview.change]}</div>
      {canPresent && <div>Unpublished drafts from the current round expire for publication when you advance.</div>}
      <div className="kdg-review-row">
        {(needsChoice || preview.change === "separate") &&
          <Button size="sm" disabled={locked} onClick={onNewReview}>Start new review</Button>}
        {canPresent && <Button size="sm" disabled={locked} onClick={() => {
          key.current ??= crypto.randomUUID();
          void send({ kind: "confirmRound", current, key: key.current });
        }}>Present as next round</Button>}
        <Button size="sm" variant="ghost" disabled={locked} onClick={() => {
          setPreview(undefined);
          setFailure(undefined);
        }}>Cancel</Button>
      </div>
    </> : <div className="kdg-review-row">
      This round covers another snapshot.
      <Button size="sm" disabled={locked} onClick={() => void send({ kind: "previewRound", current })}>
        Compare for next round
      </Button>
    </div>}
    <span role="status" className="kdg-review-busy">{pending && "Updating review…"}</span>
  </div>;
}
