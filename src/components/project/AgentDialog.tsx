import type { ProjectRef } from "../../domain/projectInstance";
import type { JournalRecords } from "../../domain/journal";
import type { ProjectFolder, SessionClaimKey, Project } from "../../domain/deck";
import { PLACE_WORDS, type NewTeamAsk, type TeamPlace } from "../../presentation/newTeamPlace";
import { offersFolderRemoval } from "../../presentation/projectsWindowView";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  agentRemoteSchemes,
  agentSessionCapabilities,
  agentSupportsNew,
  agentSupportsYolo,
  remoteValid,
  canStartFromSession,
  dialogStartingYolo,
  selectableAgents,
  defaultAgentType as pickDefaultAgentType,
  type AgentDialogTarget,
  type AgentType,
  type SessionPickRow,
  type SessionStartMode,
} from "../../domain/agents";
import type { AgentDialogResult } from "../../presentation/agentDialog";
import { NO_ROLE, ROLE_WORDS, type RoleChoice } from "../../presentation/roleChoiceView";
import { useAgents } from "../../app/useAgents";
import { useEscape } from "../../ui/useEscape";
import { useWallClock } from "../../ui/useWallClock";
import { noAutoCorrect } from "../../ui/inputProps";
import { ModalOverlay } from "../../ui/ModalOverlay";
import type { Page } from "../../app/usePagedSessionSearch";
import { useSessionPicker } from "./useSessionPicker";
import { ModelFields } from "./ModelFields";
import { useModelPick, type ModelPickDeps } from "./useModelPick";
import { CurrentPlace, NewTeamPlaceField, PlaceEffect } from "./NewTeamPlaceField";
import { useNewTeamPlace, type PlaceReads } from "./useNewTeamPlace";
import { ProjectFolderUsageDialog } from "../projects/ProjectFolderUsageDialog";
import { useFolderInquiry, type FolderInquiryDoors } from "../projects/useFolderInquiry";
import { Dropdown } from "../../ui/Dropdown";
import { AgentGlyph } from "../../ui/AgentGlyph";
import { YoloField } from "../../ui/YoloField";
import { forkPickLine, resumePickLine, resumePickView } from "../../presentation/sessionResumeView";
import { memberStartView } from "../../presentation/sessionStartView";
import { agentPickView, agentStartsBy, sourceAgentBlock } from "../../presentation/agentPickView";
import {
  SESSION_PICK_ESTIMATE_PX,
  SESSION_PICK_LIST_LABEL,
  sessionPickItems,
  sessionPickKey,
  type SessionPreset,
} from "../../presentation/sessionPickView";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { ButtonLabel } from "@keepdeck/ui-kit/Button";
import "./AgentDialog.css";

export type { AgentDialogResult } from "../../presentation/agentDialog";

const NO_FOLDERS: readonly ProjectFolder[] = [];

export interface AgentDialogProps {
  project: ProjectRef;
  journal: JournalRecords;
  target: AgentDialogTarget;
  /** The role picker's data, built against what the target team holds:
   * the roles it is open to and the address each pick takes. Data, so the
   * view decides nothing about roles itself. */
  roles: RoleChoice;
  /** Pre-selected agent type — null while there is none to preselect (the
   * catalog loading, or no agent installed). */
  defaultAgentType: AgentType | null;
  /** A session the dialog opens with, already picked. */
  preset?: SessionPreset;
  /** The role the picker opens on, when the person picked one before the
   * dialog opened. */
  role?: string;
  /** The global YOLO preference: where the toggle starts for a fresh session.
   * A continued one starts as it ran ([`dialogStartingYolo`]). The toggle is
   * shown only while the selected agent's plugin declares YOLO support. */
  defaultYolo: boolean;
  /** Whether the Experimental "Remote agents" setting is on — the "Where:
   *  Remote" option is hidden entirely unless this is true, regardless of an
   *  agent's declared capability. Required: every caller (App via the dialog
   *  spec, tests) states it explicitly so a forgotten pass can't silently
   *  hide remote. */
  remoteEnabled: boolean;
  /** The form of a team's place. Null for a member. */
  newTeam: NewTeamAsk | null;
  /** Where the team stands, while the dialog changes its place. */
  teamPlace?: TeamPlace | null;
  /** What the form asks of a picked folder (injected, the dialog stays
   * free of IPC). */
  placeReads: PlaceReads;
  /** Native folder picker; null when cancelled. Injected for the same reason. */
  pickFolder(title: string): Promise<string | null>;
  /** The project as it is now and the doors that take a folder out of it, from
   * the new team's list of folders. */
  folderRemoval?: (FolderInquiryDoors & { project: Project }) | null;
  /** One PAGE of an agent's sessions from the search index for the "Start
   * from" picker (newest first on an empty query, FTS-matched otherwise),
   * plus the full match count. Injected — the dialog stays free of IPC; the
   * dialog itself drives paging through the shared engine. */
  searchSessions(
    agent: AgentType,
    query: string,
    limit: number,
    offset: number,
  ): Promise<Page<SessionPickRow>>;
  /** How a session is already held by a pane, for the resume dimming rule
   * — running, stopped, or free. Injected (deck state stays outside). */
  sessionClaim(session: SessionClaimKey): "running" | "stopped" | null;
  /** Which of the agent's sessions are held by an OUTSIDE process right
   * now (advisory, for the resume dimming rule): ids when the registry
   * answered, `ok: false` when it could not. Injected — the same seam the
   * session search uses; a view never touches a plugin. The answer lands
   * as a second wave, exactly like the branch list: opening stays instant. */
  liveOutside(
    agent: AgentType,
  ): Promise<{ ok: true; ids: ReadonlySet<string> } | { ok: false }>;
  /** The models a fresh local member can start on ([`useModelPick`]).
   * Injected — the dialog stays free of IPC. */
  models: ModelPickDeps;
  onConfirm(result: AgentDialogResult): void;
  onCancel(): void;
  /** The person flipped the YOLO toggle. Required, like `remoteEnabled`: a
   * surface that forgot it would leave a hole in the toggle's log trail. */
  onYoloChange(on: boolean): void;
}

/**
 * Modal behind "+ Team", "Add member" and a team's "Change working
 * directory…". A new team is a name and a place ([`useNewTeamPlace`]), and a
 * standing team changes its place alone; that form stands until its request is answered, so a
 * refusal keeps what was typed. A member is an agent on its team; its type is
 * picked from the detected install catalog ([F1]).
 */
export function AgentDialog({
  project,
  journal,
  target,
  roles,
  defaultAgentType,
  preset,
  role,
  defaultYolo,
  remoteEnabled,
  newTeam,
  teamPlace = null,
  placeReads,
  pickFolder,
  folderRemoval = null,
  searchSessions,
  sessionClaim,
  liveOutside,
  models,
  onConfirm,
  onCancel,
  onYoloChange,
}: AgentDialogProps) {
  const [agentType, setAgentType] = useState<AgentType | null>(defaultAgentType);
  const [name, setName] = useState("");
  // The new team's name, seeded with the deck's own suggestion. Cleared, it
  // is asked for again.
  const [teamName, setTeamName] = useState(
    target.kind === "new-team" ? target.suggestedName : "",
  );
  // The role — picked, never typed, never picked for the person: it carries
  // what the member is FOR. Which roles the team is open to and which
  // ADDRESS a pick takes (`impl-2` past a held `impl-1`) are the domain's
  // answers, handed in as `roles`; the form only shows them.
  const [roleId, setRoleId] = useState(role ?? NO_ROLE);
  const roleAddress = roles.addressFor(roleId);
  const roleAsk = roles.askFor(roleId);
  // The person's own flip of the YOLO toggle, once there is one: it then
  // stands whatever is picked (see `yolo` below). It survives switching
  // through a non-supporting agent — only the SUBMITTED value is gated (see
  // `supportsYolo` below).
  const [flippedYolo, setFlippedYolo] = useState<boolean | null>(null);
  const flipYolo = (on: boolean) => {
    setFlippedYolo(on);
    onYoloChange(on);
  };
  const place = useNewTeamPlace({
    folders: newTeam?.folders ?? NO_FOLDERS,
    start: newTeam?.start,
    reads: placeReads,
    revision: newTeam?.revision ?? 0,
    unsure: newTeam?.unsure ?? false,
    sending: newTeam?.sending ?? false,
    moving: target.kind === "team-place" ? { from: teamPlace?.path ?? null, confirmed: teamPlace?.unconfirmed === null } : null,
    pickFolder,
  });
  // Only a new team's list takes folders out: a standing team is being moved,
  // not its project edited.
  const editableProject = target.kind === "new-team" ? folderRemoval?.project ?? null : null;
  const chooseFolder = useRef<HTMLButtonElement>(null);
  const returnTo = useRef<HTMLElement | null>(null);
  const inquiry = useFolderInquiry(
    editableProject && folderRemoval && { ...folderRemoval, project: editableProject },
    {
      removed: (folder) => {
        place.forget(folder);
        // The row and its cross are gone with the folder.
        returnTo.current = chooseFolder.current;
      },
      dismissed: (opener) => {
        returnTo.current = opener;
      },
    },
  );
  useLayoutEffect(() => {
    const back = returnTo.current;
    if (inquiry.open || !back) return;
    returnTo.current = null;
    back.focus({ preventScroll: true });
  }, [inquiry.open]);
  // "Start from" ([F8] spawn-time continuation): fresh conversation, resume,
  // or fork of one of the SELECTED agent's indexed sessions.
  const [startMode, setStartMode] = useState<SessionStartMode>(preset?.mode ?? "new");
  // "Where" — run locally (default) or against a remote native-server
  // endpoint. `remote` survives switching to a non-supporting agent; only
  // the SUBMITTED value is gated (see `canRemote`). Remote is fresh-session
  // only for now: the local worktree is moot when the agent's brain is on
  // the box, so the Worktree + Start-from sections hide while it's on.
  const [where, setWhere] = useState<"local" | "remote">("local");
  const [endpoint, setEndpoint] = useState("");
  // What the Name field was last prefilled with (a picked session's title):
  // while name === prefill the field is untouched and follows the picks,
  // an edit detaches it — SuggestedInput's state machine, hand-rolled.
  const prefillRef = useRef("");
  const { agents, loading } = useAgents();
  // The agent of the session the dialog opened on. It stays picked whatever
  // the catalog says of it, now or later: another agent cannot continue that
  // session, so the dialog says why it cannot start and waits.
  const source = preset?.handle.agent ?? null;
  const onSource = source !== null && agentType === source;
  const agentPick = agentPickView(agents, loading, agentType, source);
  const agentBlock = onSource ? sourceAgentBlock(agents, loading, source, startMode) : null;
  const supportsNew = agentSupportsNew(agents, agentType);
  const {
    resume: supportsResume,
    fork: supportsFork,
  } = agentSessionCapabilities(agents, agentType);
  // The way it starts stands with the agent, declared at the moment or not.
  const stands = (mode: SessionStartMode) => onSource && startMode === mode;
  // What this dialog is for. A NEW TEAM is a name and a directory and no
  // agent yet, a standing team's change a directory alone — none of the
  // agent fields below exist for them. A
  // MEMBER joins the team's directory: no location to choose, and a
  // continuation only while that directory is there (a create still out
  // has nothing to resume in or fork into).
  const forTeam = target.kind !== "member";
  const named = target.kind !== "new-team" || teamName.trim() !== "";
  const member = target.kind === "member" ? target : null;
  const continuations = member !== null && member.cwd !== null;
  const startModeOptions: readonly (readonly [
    mode: SessionStartMode,
    label: string,
  ])[] = [
    ...(supportsNew || stands("new") ? ([["new", "New session"]] as const) : []),
    ...(continuations && (supportsResume || stands("resume")) ? ([["resume", "Resume"]] as const) : []),
    ...(continuations && (supportsFork || stands("fork")) ? ([["fork", "Fork"]] as const) : []),
  ];
  // A notice can come up over the dialog, of work started before it: the press
  // is the notice's then.
  const surface = useRef<HTMLFormElement>(null);
  useEscape(onCancel, true, surface);

  // A continuation mode belongs to the selected agent's live adapter. Agent
  // switches (or a contribution disappearing) must not leave an unsupported
  // mode selected behind a hidden button. The opening session's agent keeps
  // its mode instead, and the dialog says why it cannot start.
  useEffect(() => {
    if (onSource) return;
    if (
      (startMode === "resume" && !supportsResume) ||
      (startMode === "fork" && !supportsFork)
    ) {
      setStartMode("new");
    }
  }, [onSource, startMode, supportsResume, supportsFork]);

  // Prefill the Name from a session title while the field is UNTOUCHED (name
  // still equals the last prefill); a hand-edited name stays the user's. The
  // previous prefill is captured BEFORE reassigning the ref — setName's updater
  // runs later, by which point prefillRef.current would already be `next`.
  const applyPrefill = (next: string) => {
    const previous = prefillRef.current;
    setName((current) => (current === previous ? next : current));
    prefillRef.current = next;
  };

  // "Start from" — which recorded session this pane continues, and whether
  // it may. Its own feature, with its own four collaborators.
  const picker = useSessionPicker({
    agentType,
    startMode,
    preset: preset ?? null,
    member: member && { ...member, project },
    records: journal[project.id],
    supportsResume,
    searchSessions,
    sessionClaim,
    liveOutside,
    onPrefill: applyPrefill,
  });
  const {
    sessionQuery,
    setSessionQuery,
    picked,
    pagedSessions,
    sessions,
    resumeBlockOf,
    pickSession,
  } = picker;

  // Snap the pre-selected type onto the installed set once detection resolves
  // (the default may have been a not-installed one, or none while the
  // catalog was loading) ([F1]). The trigger
  // is the detected AGENTS; the current type is read through a ref so a type
  // change this effect causes does not re-run it.
  const snapRef = useRef({ onSource, agentType });
  snapRef.current = { onSource, agentType };
  useEffect(() => {
    const { onSource, agentType } = snapRef.current;
    if (onSource) return;
    const offered = selectableAgents(agents);
    if (offered.length && !offered.some((a) => a.id === agentType)) {
      setAgentType(pickDefaultAgentType(agents));
    }
  }, [agents]);

  const supportsYolo = agentSupportsYolo(agents, agentType);
  // The schemes the selected agent speaks (codex ws/wss, opencode http/https)
  // — null when the agent is local-only OR declares remote with no schemes.
  // canRemote keys off this (not just supportsRemote) so a malformed empty-
  // schemes declaration doesn't dangle a "Remote" option whose Create can
  // never enable.
  const remoteSchemes = agentRemoteSchemes(agents, agentType);
  // Remote needs BOTH the experimental setting on AND the agent declaring
  // non-empty schemes — so a default install (setting off) never shows the
  // option, and a non-remote/malformed agent never gets a target either.
  const canRemote = remoteEnabled && remoteSchemes !== null;
  // `remote` is only on while the selected agent can honor it; switching to a
  // non-remote agent silently drops it (the Where section hides), and the
  // submitted value is gated here so an unsupported agent never gets a target.
  const remote = where === "remote" && canRemote;
  const start = memberStartView(target, startMode, remote);
  const modelPick = useModelPick(member && startMode === "new" && !remote ? agentType : null, models);
  const endpointOk = remoteValid(endpoint, remote ? remoteSchemes : null);
  // A pick is only usable for the CURRENTLY selected agent. Switching agents
  // clears `picked`, but a click on a row still showing from the previous
  // agent (during the search's debounce window) can set a cross-agent handle;
  // narrow it to null so it can't be resumed/forked — or highlighted — under
  // the wrong agent. One derived value, so no read site can forget the guard.
  const validPick =
    picked && picked.handle.agent === agentType ? picked : null;
  const pickedBlock = validPick ? resumeBlockOf(validPick) : null;
  const resumeAnswer = startMode === "resume" && validPick ? resumePickView(pickedBlock, validPick.handle.cwd) : null;
  // A CLI that cannot start says so by itself, and then nothing claims a resume.
  const resume = resumeAnswer?.kind === "ready" && agentBlock !== null ? null : resumeAnswer;
  // The list may hold the same session recorded in another folder: the answer
  // is not about that row.
  const isPick = ({ handle }: SessionPickRow) =>
    validPick !== null &&
    handle.sessionId === validPick.handle.sessionId &&
    handle.cwd === validPick.handle.cwd;
  const pickListed = sessions.some(isPick);
  const yolo = flippedYolo ?? dialogStartingYolo(defaultYolo, startMode, validPick);
  // The sessions' ages read the app's one wall clock — a clock read in
  // render re-worded every row on every keystroke. Memoized: a keystroke
  // elsewhere in the dialog must not rebuild the list (and re-key the
  // window's measurements).
  const now = useWallClock();
  const pickedId = validPick?.handle.sessionId ?? null;
  const { loadingMore } = pagedSessions;
  const pickItems = useMemo(
    () =>
      sessionPickItems(sessions, {
        loadingMore,
        blockOf: startMode === "resume" ? resumeBlockOf : null,
        pickedId,
        now,
      }),
    [sessions, loadingMore, startMode, resumeBlockOf, pickedId, now],
  );
  const sessionOk = canStartFromSession(startMode, validPick !== null, pickedBlock === null);
  // Remote is a fresh session on the box: it only needs a valid endpoint.
  // A member takes a role whatever it starts from — fresh, resumed or
  // forked, it is on the team under an address teammates can write to.
  const location = place.view.location;
  const valid = forTeam
    ? location !== null && named && !newTeam?.sending
    : agentBlock === null &&
      agentStartsBy(agents, agentType, startMode) &&
      roleAddress !== null &&
      !modelPick.view?.blocked &&
      (remote ? endpointOk : sessionOk);

  return (
    <ModalOverlay>
      <form
        ref={surface}
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid)
            onConfirm({
              agentType,
              name,
              ...(location && { location }),
              yolo: yolo && supportsYolo,
              ...(remote && endpointOk ? { remoteEndpoint: endpoint.trim() } : {}),
              ...(modelPick.view && { modelChoice: modelPick.pick }),
              ...(startMode !== "new" &&
                validPick && {
                  session: { mode: startMode, handle: validPick.handle },
                }),
              ...(target.kind === "new-team" && {
                teamName: teamName.trim(),
              }),
              ...(member && roleAsk !== null && { role: roleAsk }),
            });
        }}
      >
        <h2 className="form__title">
          {target.kind === "member"
            ? `New member of “${target.teamName}”`
            : target.kind === "team-place"
              ? PLACE_WORDS.changeTitle(target.teamName)
              : PLACE_WORDS.title(newTeam?.project)}
        </h2>

        {target.kind === "new-team" && (
          <>
            <span className="form__label">Team name</span>
            <input
              {...noAutoCorrect}
              className="form__input"
              value={teamName}
              onChange={(e) => setTeamName(e.target.value)}
              readOnly={newTeam?.sending}
              placeholder={target.suggestedName}
              aria-label="Team name"
              autoFocus
            />
          </>
        )}

        {member && (
          <>
            <span className="form__label">Name</span>
            <input
              {...noAutoCorrect}
              className="form__input"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Optional — defaults to the agent number"
              aria-label="Agent name"
            />

            <span className="form__label">Agent</span>
            {/* A list, not a row of buttons: installed agents grow with the
                plugins, and a row wraps into a wall where a list just gains
                a line. */}
            {agentPick.kind === "notice" && (
              <span className="form__agent-notice" role="status">
                {agentPick.text}
              </span>
            )}
            {agentPick.kind === "pick" && (
              <Dropdown
                className="form__agent-pick"
                ariaLabel="Agent"
                options={agentPick.options.map((a) => ({
                  value: a.id,
                  label: (
                    <span className="form__agent-option">
                      <AgentGlyph icon={a.icon} />
                      {a.label}
                    </span>
                  ),
                }))}
                value={agentPick.value}
                onChange={setAgentType}
              />
            )}
            {agentBlock !== null && (
              <span className="form__error" role="status">
                {agentBlock}
              </span>
            )}
          </>
        )}

        <ModelFields {...modelPick} />

        {member && (
          <>
            <span className="form__label">{ROLE_WORDS.label}</span>
            <Dropdown
              className="form__role-pick"
              options={roles.optionsFor(roleId)}
              value={roleId}
              onChange={setRoleId}
              ariaLabel={ROLE_WORDS.label}
            />
            {/* The ADDRESS under the field, said in words: the picker names
                what the member is for; the address is what a teammate types,
                and only it tells two implementers apart. Bare, it read as a
                duplicate of the pick ("Lead … lead"); as a sentence it is
                what it is. */}
            {roleAddress !== null ? (
              <span className="form__role-hint">
                {ROLE_WORDS.writeTo} <code className="form__role-address">{roleAddress}</code>
              </span>
            ) : (
              <span className="form__role-hint">{roles.unpickedHint}</span>
            )}
          </>
        )}

        {member && canRemote && (
          <>
            <span className="form__label">Where</span>
            <Segmented
              ariaLabel="Where"
              options={[
                { value: "local" as const, label: "Local" },
                { value: "remote" as const, label: "Remote" },
              ]}
              value={where}
              onChange={(val) => {
                setWhere(val);
                // Remote is fresh-session only for now — drop any picked
                // continuation so the Start-from picker doesn't dangle.
                if (val === "remote") setStartMode("new");
              }}
            />
            {remote && (
              <>
                <span className="form__label">Endpoint</span>
                <input
                  {...noAutoCorrect}
                  className="form__input"
                  value={endpoint}
                  onChange={(e) => setEndpoint(e.target.value)}
                  placeholder={`${remoteSchemes?.[0] ?? "ws"}://host:port — a running agent server`}
                  aria-label="Remote agent server endpoint"
                />
                {!endpointOk && endpoint.length > 0 && (
                  <span className="form__error">
                    Enter a valid {remoteSchemes?.join("/") ?? "ws"}:// endpoint
                  </span>
                )}
              </>
            )}
          </>
        )}

        {!remote && continuations && (
          <>
            <span className="form__label">Start from</span>
            <Segmented
              ariaLabel="Start from"
              options={startModeOptions.map(([mode, label]) => ({ value: mode, label }))}
              value={startMode}
              onChange={setStartMode}
            />
          </>
        )}

        {start && (
          <div className="form__start">
            {start.label} <bdi dir="ltr">{start.value}</bdi>
          </div>
        )}

        {startMode !== "new" && !remote && (
          <>
            <div className="form__sessions-bar">
              <input
                {...noAutoCorrect}
                className="form__input form__sessions-search"
                value={sessionQuery}
                onChange={(e) => setSessionQuery(e.target.value)}
                placeholder="Search sessions — content, titles"
                aria-label="Search sessions"
              />
              {pagedSessions.total > 0 && (
                <span className="form__sessions-count">
                  {pagedSessions.hasMore
                    ? `${sessions.length} of ${pagedSessions.total}`
                    : `${pagedSessions.total}`}
                </span>
              )}
            </div>
            <VirtualList
              items={pickItems}
              itemKey={sessionPickKey}
              estimate={SESSION_PICK_ESTIMATE_PX}
              className="form__sessions"
              // Explicit: WebKit drops the list role of a `list-style: none`
              // ul, and the name would sit on a generic element.
              role="list"
              ariaLabel={SESSION_PICK_LIST_LABEL}
              spacer={{ as: "ul", className: "form__sessions-list" }}
              item={{ as: "li" }}
              onReachEnd={pagedSessions.loadMore}
              render={(item) => {
                if (item.kind === "more") {
                  return (
                    // The words are its text — read on reaching it — and the
                    // spinner beside them only for the eye.
                    <div className="form__session-more">
                      <span className="form__session-spinner" aria-hidden />
                      <span className="form__session-more-label">{item.label}</span>
                    </div>
                  );
                }
                if (item.kind === "empty") {
                  return <div className="form__session-empty">{item.text}</div>;
                }
                const answer = resume && isPick(item.row) ? resume : null;
                const meta = answer ? resumePickLine(answer, item.row.mtime, now) : item.meta;
                return (
                  <button
                    type="button"
                    className={`form__session${item.active ? " form__session--active" : ""}${
                      item.blocked ? " form__session--blocked" : ""
                    }${item.busy ? " form__session--busy" : ""}${
                      item.seam ? " form__session--seam" : ""
                    }`}
                    onClick={() => pickSession(item.row)}
                  >
                    <span className="form__session-name">{item.name}</span>
                    <span
                      className={`form__session-meta${answer ? ` agent-dialog__answer--${answer.kind}` : ""}`}
                      title={answer ? meta : undefined}
                    >
                      {meta}
                    </span>
                  </button>
                );
              }}
            />
            {/* The picked row says the check and its answer. Here they are said
                aloud, whether or not the row is in view. */}
            {startMode === "resume" && <span className="kd-sr" role="status">{resume?.text}</span>}
            {/* A pick the list does not hold has no row to say it. */}
            {resume && !pickListed && (
              <span
                className={`agent-dialog__resume agent-dialog__resume--${resume.kind} ${resume.kind === "refused" ? "form__error" : "form__git"}`}
                aria-hidden
                title={resume.text}
              >
                <ButtonLabel text={resume.text} alternatives={resume.alternatives} />
              </span>
            )}
            {startMode === "fork" && validPick && agentBlock === null && (
              <span className="form__git">{forkPickLine(validPick.handle)}</span>
            )}
          </>
        )}

        {teamPlace && <CurrentPlace now={teamPlace} />}
        {newTeam && (
          // Held while the create is out: what is shown is what was sent.
          <fieldset className="team-place__fields" disabled={newTeam.sending}>
            <NewTeamPlaceField
              place={place}
              onRemoveFolder={editableProject && offersFolderRemoval(editableProject) ? (folder, worktrees, opener) => {
                if (!inquiry.open) inquiry.check("remove", { ...folder, worktrees }, opener);
              } : null}
              chooseRef={chooseFolder}
            />
          </fieldset>
        )}
        {teamPlace && <PlaceEffect now={teamPlace} />}
        {newTeam?.refusal && !newTeam.sending && (
          <p className="team-place__error kd-selectable" role="alert">{newTeam.refusal}</p>
        )}

        {member && supportsYolo && <YoloField checked={yolo} onChange={flipYolo} />}

        <div className="form__actions">
          <button type="button" className="form__cancel" onClick={onCancel}>
            Cancel
          </button>
          <button type="submit" className="form__create" disabled={!valid}>
            {forTeam
              ? <ButtonLabel text={place.view.submit} alternatives={place.view.submits} />
              : startMode === "resume" && !remote
                ? "Resume session"
                : startMode === "fork" && !remote
                  ? "Fork session"
                  : "Add member"}
          </button>
        </div>
      </form>
      {inquiry.dialog && <ProjectFolderUsageDialog {...inquiry.dialog} />}
    </ModalOverlay>
  );
}
