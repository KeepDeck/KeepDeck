import { useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { PaneSnapshot, ReviewSummary, TeamSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon } from "@keepdeck/ui-kit";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import type { BranchReviewAssignment } from "./branchReviewAssignment";
import { reviewRecipientChoices, reviewRecipientLabel } from "./ReviewRecipients";
import { reviewErrors } from "./reviewMessages";

type Props = {
  model: BranchReviewAssignment;
  reviewUid: string;
  summary?: ReviewSummary;
  snapshot: string;
  anchor: HTMLButtonElement;
  panes: PaneSnapshot[];
  teams?: TeamSnapshot[];
  id: string;
  close(): void;
};

export function BranchReviewImplementer({ model, reviewUid, summary, snapshot, anchor, panes, teams, id, close }: Props) {
  const panel = useRef<HTMLDivElement>(null);
  const [anchorRef] = useState(() => ({ current: anchor }));
  const form = useRef<HTMLFormElement>(null);
  const [selected, setSelected] = useState<{ id: string; roster: object }>();
  const choiceName = useId();
  const { busy, review, assignment, seats, failure, updated } = useSyncExternalStore(model.subscribe, model.getSnapshot);
  const active = assignment?.assignmentUuid;
  const people = useMemo(() => reviewRecipientChoices(seats, panes, teams), [seats, panes, teams]);
  const available = useMemo(() => seats.filter(seat => seat.assignmentUuid !== active), [seats, active]);
  const roster = useMemo(() => ({ assignment, size: seats.length }), [assignment, seats]);
  const options = useMemo(() => available.map(({ assignmentUuid }) => <label key={assignmentUuid}>
    <input type="radio" name={choiceName} value={assignmentUuid} />
    <bdi>{reviewRecipientLabel(people, assignmentUuid)}</bdi>
  </label>), [available, choiceName, people]);
  const choice = selected?.roster === roster ? selected.id : "";
  const number = review?.number ?? summary?.number;
  const label = number === undefined ? undefined : `Review #${number}`;

  const expected = summary?.current;
  useLayoutEffect(() => model.open(reviewUid, snapshot, expected), [model, reviewUid, snapshot, expected]);
  useLayoutEffect(() => { form.current?.reset(); }, [roster]);
  useLayoutEffect(() => {
    if (!anchor.isConnected) close();
  });
  useAwayClose(true, close, anchorRef, panel);

  function dismiss() {
    anchor.focus({ preventScroll: true });
    close();
  }

  return <FloatingPanel id={id} anchorRef={anchorRef} panelRef={panel} className="kdg-implementer-panel"
    aria-labelledby={id + "-title"} aria-busy={busy} tabIndex={-1}
    onShown={() => panel.current?.focus({ preventScroll: true })} onAnchorHidden={close}
    onKeyDown={event => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
      event.stopPropagation();
      dismiss();
    }}>
    <header className="kdg-review-row">
      <h2 id={id + "-title"}>{label ? `Implementer · ${label}` : "Implementer"}</h2>
      <Button size="sm" variant="ghost" label="Close implementer" onClick={dismiss}><CloseIcon /></Button>
    </header>
    {label && <p>The implementer can submit fixes to {label} in the next round and mark them ready for review.
      {" "}Use Notify to send a review link.</p>}
    {busy && <p role="status">Updating assignment…</p>}
    {failure && <p role="alert">{reviewErrors[failure]}</p>}
    {updated && <p role="status">{updated === "removed" ? "Implementer removed." : "Implementer assigned."}</p>}
    {assignment !== undefined && <>
      <p>{active ? <>Assigned to <bdi>{reviewRecipientLabel(people, active)}</bdi></> : "No implementer assigned."}</p>
      {available.length ? <form ref={form} onChange={event => {
        const radio = event.target;
        if (radio instanceof HTMLInputElement && radio.name === choiceName) {
          setSelected({ id: radio.value, roster });
        }
      }}>
        <fieldset disabled={busy}>
          <legend>Choose implementer</legend>
          {options}
        </fieldset>
      </form> : <p>
        {active && seats.length ? "No other agents are available on this working copy."
          : "No agents are available on this working copy. Start an agent here, then refresh."}
      </p>}
    </>}
    <footer className="kdg-review-row">
      {active ? <Button size="sm" variant="ghost" disabled={busy}
        onClick={() => { setSelected(undefined); void model.assign(null); }}>Remove</Button>
        : <Button size="sm" variant="ghost" onClick={dismiss}>{updated ? "Done" : "Cancel"}</Button>}
      {(failure || !busy && !available.length) && <Button size="sm" variant="ghost" disabled={busy}
        onClick={() => { setSelected(undefined); void model.refresh(); }}>Refresh assignment</Button>}
      {assignment !== undefined && available.length > 0 && <Button size="sm" variant="primary" disabled={busy || !choice}
        onClick={() => { setSelected(undefined); void model.assign(choice); }}>{active ? "Change implementer" : "Assign"}</Button>}
    </footer>
  </FloatingPanel>;
}
