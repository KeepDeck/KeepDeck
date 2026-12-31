import type { GitOperations, GitSnapshot, GitSyncOption, GitSyncReason } from "@keepdeck/plugin-api";
import { Button, ChevronDownIcon } from "@keepdeck/ui-kit";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import { useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { BranchPushForm } from "./BranchPushForm";
import { explanation } from "./ContactForm";
import { FetchForm } from "./FetchForm";
import { reasons } from "./GitActivity";
import { gitName } from "./names";
import type { PlanTarget, TrackingTarget } from "./objectMenu";
import { PullForm, PullStrategy } from "./PullForm";
import type { Session, SessionState } from "./session";
import { defaultSync, primarySync, syncDestinations, type SyncKind } from "./syncModel";
import { ToolbarFace } from "./ToolbarFace";
import { TrackingForm } from "./TrackingForm";

const labels = { fetch: "Fetch", pull: "Pull", push: "Push" };
const checkingSettings = "Checking local settings…";
const reviews = { fetch: "Review fetch", pull: "Review pull", push: "Review outgoing commits" };
const strategies = { ffOnly: "FF only", merge: "Merge", rebase: "Rebase" };
const access = { anonymous: "Anonymous", sshAgent: "SSH agent", systemCredentials: "System credentials" };
const prompts: Record<GitSyncReason, string> = {
  chooseAccess: "Choose how to connect to this address.",
  chooseRemote: "Choose a destination for this operation.",
  differentAddress: "The push address differs from the fetch address.",
  differentBranch: "The destination has a different branch name.",
  publish: "This may publish a new branch.",
};
type Menu = { kind: SyncKind; review?: boolean; remote?: string; connection?: boolean; tracking?: TrackingTarget };
interface Props {
  session: Session;
  git: GitOperations;
  snapshot: GitSnapshot;
  state: SessionState;
  busy: boolean;
  menuDisabled: boolean;
  review(target: PlanTarget): void;
}

function target(option: GitSyncOption) {
  return gitName(option.remote) + (option.reference ? " · " + gitName(option.reference) : "") +
    " · " + access[option.access] + " · " + gitName(option.address);
}

function destination(option: GitSyncOption) {
  const branch = option.reference?.replace(/^refs\/heads\//, "");
  return gitName(option.remote) + (branch ? "/" + gitName(branch) : "");
}

// Dropdowns in the review forms place their list in the owning window.
// Follow the expanded control, including its initial focus before first paint.
function dropdownLayer(root: RefObject<HTMLElement | null>) {
  return {
    get current() {
      const owner = root.current?.querySelector('[aria-haspopup="listbox"][aria-expanded="true"]');
      const id = owner?.getAttribute("aria-controls");
      return id ? owner?.ownerDocument.getElementById(id) ?? null : null;
    },
  };
}

export function SyncToolbar(props: Props) {
  const { session, state, snapshot, busy } = props;
  const catalog = state.sync?.ok ? state.sync.value : undefined;
  const strategy = state.syncPreferences?.pull ?? defaultSync.pull;
  const root = useRef<HTMLDivElement>(null);
  const anchor = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [menu, setMenu] = useState<Menu>();
  const id = useId();
  const open = !!menu;
  useAwayClose(open, () => setMenu(undefined), root, dropdownLayer(root));
  useLayoutEffect(() => {
    const node = panel.current;
    const container = node?.closest(".kdg-panel");
    const toolbar = root.current;
    if (!node || !container || !toolbar) return;
    const measure = () => {
      node.style.maxHeight = Math.max(0, container.getBoundingClientRect().bottom - node.getBoundingClientRect().top - 6) + "px";
    };
    const observer = new ResizeObserver(measure);
    observer.observe(container);
    observer.observe(toolbar);
    measure();
    return () => observer.disconnect();
  }, [open]);
  useLayoutEffect(() => {
    if (menu) panel.current?.focus({ preventScroll: true });
  }, [menu]);
  function close() {
    setMenu(undefined);
    anchor.current?.focus({ preventScroll: true });
  }
  function toggle(kind: SyncKind, button: HTMLButtonElement) {
    if (menu?.kind === kind) return close();
    anchor.current = button;
    setMenu({ kind });
  }
  function run(kind: SyncKind | "fetchAll", intent: string, click: MouseEvent) {
    if (busy) return;
    void session.startSync(snapshot, kind, intent, click);
    if (menu) close();
  }
  function split(kind: SyncKind) {
    const choice = primarySync(catalog, kind);
    const name = labels[kind];
    const expanded = menu?.kind === kind;
    const running = state.cancellingSync && state.applying === (kind === "push" ? "publishBranch" : kind);
    const stopping = state.cancellingSync === "requested";
    const title = !state.sync && !busy ? checkingSettings : name + (kind === "pull" ? " · " + strategies[strategy] : "") +
      (choice ? " · " + target(choice) : " · Choose options");
    return <div className="kdg-split" data-kind={kind}>
      <Button size="sm" variant="ghost" className="kdg-tool" label={name} title={title} disabled={busy || !state.sync}
        data-git-sync={choice?.intentId} data-git-sync-kind={choice && kind} data-git-sync-access={choice?.access}
        expanded={choice ? undefined : expanded} controls={!choice && expanded ? id : undefined}
        onClick={event => choice ? run(kind, choice.intentId, event.nativeEvent) : toggle(kind, event.currentTarget)}>
        <ToolbarFace name={name} icon={kind} />
      </Button>
      {running ? <Button size="sm" variant="ghost" disabled={stopping} onClick={session.cancelSync}
        title={stopping ? "Stop requested" : state.cancellingSync === "failed" ? "Retry stop request" : "Cancel " + name}>
        <span role="status" aria-label={name + (stopping ? " stopping" : " in progress")}>{stopping ? "…" : "■"}</span>
      </Button> : <Button size="sm" variant="ghost" title={name + " options"} disabled={props.menuDisabled && !expanded}
        expanded={expanded} controls={expanded ? id : undefined} onClick={event => toggle(kind, event.currentTarget)}>
        <ChevronDownIcon />
      </Button>}
    </div>;
  }
  const branch = snapshot.head.kind === "branch" && typeof snapshot.head.branch === "string";
  return <div ref={root} className="kdg-sync" onKeyDown={event => {
    if (!menu || event.defaultPrevented || event.nativeEvent.isComposing || event.key !== "Escape") return;
    event.stopPropagation();
    event.preventDefault();
    close();
  }}>
    {split("fetch")}
    {branch && split("pull")}
    {branch && split("push")}
    {menu && <div ref={panel} tabIndex={-1} role="dialog" id={id} className="kdg-sync-panel"
      aria-label={labels[menu.kind] + " options"}>
      <SyncMenu {...props} menu={menu} change={setMenu} close={close} run={run} />
    </div>}
  </div>;
}

function SyncMenu({ menu, change, close, run, git, session, state, snapshot, busy, review }: Props & {
  menu: Menu;
  change(menu: Menu): void;
  close(): void;
  run(kind: SyncKind | "fetchAll", intent: string, click: MouseEvent): void;
}) {
  const { kind } = menu;
  const common = { git, session, snapshot, busy, leaving: false, close };
  const catalog = state.sync?.ok ? state.sync.value : undefined;
  const preferences = state.syncPreferences ?? defaultSync;
  const revision = state.settingsRevision ?? 0;
  const head = snapshot.head;
  const branch = head.kind === "branch" && typeof head.branch === "string" ? head.branch : undefined;
  const tracking = snapshot.repository?.refs.find(ref => ref.name === "refs/heads/" + branch)?.upstream;
  const upstream = typeof tracking === "string" ? tracking : null;
  function track(suggested?: string, current = upstream) {
    if (branch) change({ kind, tracking: { kind: "setUpstream", branch, upstream: current, suggested } });
  }
  if (menu.tracking) return <TrackingForm {...common} target={menu.tracking} revision={revision}
    start={(plan, click) => { void session.startPlan(snapshot, plan, click); close(); }} />;
  if (menu.review) {
    if (kind === "fetch") return <FetchForm {...common} initialRemote={menu.remote} />;
    if (!branch || head.kind !== "branch") return null;
    if (kind === "push") return <BranchPushForm {...common} branch={branch} oid={head.oid} revision={revision}
      initialRemote={menu.remote} track={track} />;
    return <PullForm key={upstream} {...common} branch={branch} upstream={upstream} strategy={preferences.pull}
      track={() => track()} review={target => { close(); review(target); }} />;
  }
  const choices = catalog?.[kind];
  const primary = primarySync(catalog, kind);
  const last = state.recent?.[0];
  const denied = last?.action === "operation" && last.command === (kind === "push" ? "publishBranch" : kind) &&
    last.outcome === "remoteCredentials";
  const expanded = !primary || (menu.connection ?? denied);
  const all = kind === "fetch" && catalog?.fetchAll;
  return <section className="kdg-plan-form">
    <header><strong>{labels[kind]}{primary && !expanded && <> · <bdi>{destination(primary)}</bdi></>}</strong>
      <Button size="sm" variant="ghost" onClick={close}>Close</Button></header>
    {kind === "fetch" && <p>Update tracking refs without changing your files.</p>}
    {kind === "push" && <p>Send local commits. Review outgoing commits to force push with lease.</p>}
    {kind === "pull" && <>
      <PullStrategy value={preferences.pull} disabled={busy} change={pull => session.chooseSync(snapshot, { pull })} />
      <p>{{ ffOnly: "Stop if a fast-forward isn’t possible.", merge: "Fast-forward when possible. Otherwise merge.",
        rebase: "Replay local commits on the upstream branch." }[preferences.pull]}</p>
      {!upstream && !primary && <Button size="sm" disabled={busy} onClick={() => track()}>Set upstream</Button>}
    </>}
    <div className="kdg-sync-actions">
      <Button size="sm" disabled={busy} onClick={() => change({ kind, review: true,
        remote: primary?.remote ?? (kind === "fetch" ? preferences.remote ?? undefined : undefined) })}>{reviews[kind]}</Button>
      {primary && <Button size="sm" variant="ghost" expanded={expanded} title={target(primary)}
        label="Connection" onClick={() => change({ kind, connection: !expanded })}>Connection…</Button>}
    </div>
    {denied && <p role="alert">{reasons.remoteCredentials}</p>}
    {kind === "push" && expanded && primary &&
      <p>The main Push button sends to <strong><bdi>{destination(primary)}</bdi></strong>.</p>}
    {kind === "push" && expanded && choices?.some(option => !option.primary) &&
      <p>Remember access saves only the access method. The Push destination stays the same.</p>}
    {!state.sync ? <p role="status">{checkingSettings}</p> :
      !state.sync.ok ? <p role="alert">{reasons[state.sync.error]}</p> :
      !choices?.length && <p>No quick action available. Check the remote and branch settings.</p>}
    {expanded && choices && syncDestinations(choices).map(({ key, first, choices: options }) =>
      <div key={key} className="kdg-sync-option">
      <strong><bdi>{destination(first)}</bdi></strong>
      <code className="kd-selectable"><bdi>{gitName(first.address)}</bdi></code>
      {first.reason && <p>{prompts[first.reason]}</p>}
      {options.map(option => <div key={option.access}>
        <p>{explanation[option.access]}</p>
        <Button size="sm" disabled={busy} data-git-sync={option.intentId} data-git-sync-kind={kind}
          data-git-sync-access={option.access} label={labels[kind] + " · " + target(option)}
          onClick={event => run(kind, option.intentId, event.nativeEvent)}>
          {option.reason === "publish" ? "Publish branch" : labels[kind]} · {access[option.access]}
        </Button>
        {option.primary ? <span>Current choice</span> : <Button size="sm" variant="ghost" disabled={busy}
          label={"Remember " + target(option)} onClick={() => session.chooseSync(snapshot, { kind, option })}>
          {kind === "fetch" ? "Remember source and access" : "Remember access"}
        </Button>}
      </div>)}
    </div>)}
    {all && catalog && <div className="kdg-sync-option">
      {catalog.fetch.filter(item => item.reason !== "chooseAccess").map(item =>
        <bdi key={item.intentId}>{target(item)}</bdi>)}
      <Button size="sm" disabled={busy} data-git-sync={all} data-git-sync-kind="fetchAll"
        onClick={event => run("fetchAll", all, event.nativeEvent)}>Fetch all remotes</Button>
    </div>}
  </section>;
}
