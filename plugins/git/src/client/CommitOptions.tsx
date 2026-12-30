import type { GitCommitPlan, GitSnapshot } from "@keepdeck/plugin-api";
import { Button, Checkbox, noAutoCorrect } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { ConfirmPlan } from "./NavigationForm";
import { canPrepareCommit, type Session, type SessionState } from "./session";
import { hasStaged } from "./workingRows";

interface Props {
  state: SessionState;
  session: Session;
  snapshot: GitSnapshot;
  disabled: boolean;
}

// Accept one OpenSSH public line from an explicit paste. Never insert the
// clipboard contents into the DOM. The host validates the actual key.
function PublicKey({ prepare }: { prepare(key: string): void }) {
  const [invalid, setInvalid] = useState(false);
  return <>
    <label>Paste a public SSH key to review
      <input type="text" {...noAutoCorrect} placeholder="ssh-ed25519 …"
        value="" aria-invalid={invalid} onChange={() => setInvalid(true)}
        onDrop={event => event.preventDefault()} onPaste={event => {
          event.preventDefault();
          const line = event.clipboardData.getData("text/plain");
          const match = line.length <= 4096 && !line.includes("\0") &&
            /^ssh-ed25519[ \t]+([a-zA-Z0-9+/]{68})(?:[ \t]+[^\r\n]*)?\r?\n?$/.exec(line);
          setInvalid(!match);
          if (match) prepare("ssh-ed25519 " + match[1]);
        }} />
    </label>
    {invalid && <span role="alert">Paste one ssh-ed25519 public key from a .pub file.</span>}
    <span>Use the public key for a key loaded in your SSH agent. Never paste a private key.</span>
  </>;
}

function Approval({ plan, session, snapshot, disabled }: Props & { plan: GitCommitPlan }) {
  const [replace, setReplace] = useState(false);
  const [sign, setSign] = useState(false);
  const { amend, fingerprint } = plan;
  const heading = useRef<HTMLElement>(null);
  useLayoutEffect(() => { heading.current?.focus(); }, []);
  return <>
    <strong ref={heading} tabIndex={-1}>Review commit</strong>
    <div>{hasStaged(snapshot.changes) ? "Staged tree" : "Unchanged tree"} <code className="kd-selectable">{plan.tree}</code></div>
    {amend && <>
      <div>Replace <code className="kd-selectable">{amend.replaced}</code></div>
      <div>{amend.parents.length ? "Parents" : "Root commit · No parents"}
        {amend.parents.map((oid, i) => <div key={i}><code className="kd-selectable">{oid}</code></div>)}
      </div>
      <span role="alert">{amend.published
        ? "A remote-tracking branch contains this commit. Rewriting published history can disrupt collaborators."
        : "This rewrites history. Local references can’t rule out an earlier push."}</span>
      <label className="kdg-choice"><Checkbox checked={replace} disabled={disabled}
        onChange={event => setReplace(event.currentTarget.checked)} />Replace this commit</label>
    </>}
    {fingerprint && <>
      <div>SSH fingerprint <code className="kd-selectable">{fingerprint}</code></div>
      <label className="kdg-choice"><Checkbox checked={sign} disabled={disabled}
        onChange={event => setSign(event.currentTarget.checked)} />Sign with this key</label>
    </>}
    <div className="kdg-actions">
      <Button size="sm" onClick={session.dismissCommit}>Cancel</Button>
      <ConfirmPlan plan={plan} label={amend ? fingerprint ? "Sign and amend" : "Amend commit" : "Sign and commit"}
        disabled={disabled || (!!amend && !replace) || (!!fingerprint && !sign)}
        start={(approved, click) => void session.commit(snapshot, click, approved)} />
    </div>
  </>;
}

export function CommitOptions(props: Props & { editDisabled: boolean }) {
  const { state, session, snapshot, disabled } = props;
  const { amend = false, sign = false } = state.options ?? {};
  const review = state.commitReview;
  useLayoutEffect(() => () => session.dismissCommit(), [session]);
  return <>
    <div className="kdg-options-row">
      {snapshot.head.kind !== "unborn" && <label className="kdg-choice">
        <Checkbox checked={amend} disabled={props.editDisabled}
          onChange={event => session.setCommitOptions({ amend: event.currentTarget.checked, sign })} />Amend last commit
      </label>}
      <label className="kdg-choice">
        <Checkbox checked={sign} disabled={props.editDisabled}
          onChange={event => session.setCommitOptions({ amend, sign: event.currentTarget.checked })} />Sign with SSH
      </label>
    </div>
    {state.options && <div className="kdg-approval">
      {review?.kind === "failed" && <span role="alert">{reasons[review.error]}</span>}
      {state.committing ? <span role="status">Committing…</span> :
        review?.kind === "preparing" ? <Button size="sm" onClick={session.dismissCommit}>Cancel review</Button> :
        review?.kind === "ready" ? <Approval {...props} key={review.plan.token} plan={review.plan} /> :
        sign ? canPrepareCommit(state) && !disabled
          ? <PublicKey prepare={key => void session.prepareCommit(snapshot, key)} />
          : <span>Enter a message and stage changes or select Amend before signing.</span>
        : <Button size="sm" disabled={disabled || !canPrepareCommit(state)}
            onClick={() => void session.prepareCommit(snapshot, null)}>Review amendment</Button>}
    </div>}
  </>;
}
