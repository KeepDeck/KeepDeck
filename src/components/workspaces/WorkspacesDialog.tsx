import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { findTeam, type RepoCheckout, type UnheldRemovalRequest, type Workspace } from "../../domain/deck";
import { intentOutcomeText } from "../../presentation/lifecycleWords";
import type { FolderUsage } from "../../ipc/generated/lifecycle/FolderUsage";
import type { WorkspacePatch } from "../../ipc/generated/lifecycle/WorkspacePatch";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import {
  WORKSPACES_WORDS,
  folderDialogView,
  offersFolderRemoval,
  projectFolderGroups,
  recordedFolder,
  teamDirectoryNotice,
  workspacesWindowView,
  type FolderCheckState,
  type FolderDialogState,
  type FolderGitInfo,
  type WorkspaceListGroup,
  type WorkspacePageView,
} from "../../presentation/workspacesWindowView";
import type { PlaceStart } from "../../presentation/newTeamPlace";
import { Button } from "../../ui/Button";
import { CloseButton } from "../../ui/CloseButton";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { useEscape } from "../../ui/useEscape";
import { ProjectFolderAdd, ProjectFolderGroups, type ProjectFolderRow, type TeamDoors } from "./ProjectFolders";
import { ProjectFolderChangeDialog } from "./ProjectFolderChangeDialog";
import { ProjectFolderUsageDialog } from "./ProjectFolderUsageDialog";
import { WorktreesSection } from "./WorktreesSection";
import { useProjectFolderChange, type ProjectFolderChangeDoors } from "./useProjectFolderChange";

export interface WorkspacesDialogProps extends ProjectFolderChangeDoors {
  workspaces: Workspace[];
  activeId: string;
  /** The workspace whose page is open, when one was picked or named. */
  focus: string | null;
  onFocus(wsId: string): void;
  onRestore(wsId: string): void;
  onArchive(wsId: string): void;
  onCloseWorkspace(wsId: string): void;
  /** Edit the page's workspace; the domain's answer comes back. */
  onUpdate(workspace: Workspace, patch: WorkspacePatch): Promise<IntentOutcome>;
  onAddFolder(workspace: WorkspaceRef, path: string): Promise<IntentOutcome>;
  folderUsage(workspace: WorkspaceRef, folderId: string): Promise<FolderUsage>;
  onDetachFolder(workspace: WorkspaceRef, folderId: string): Promise<IntentOutcome>;
  inspectRepo(path: string): Promise<FolderGitInfo>;
  listWorktrees(repo: string): Promise<RepoCheckout[]>;
  /** What the lifecycle says holds a folder. */
  claimsOn(path: string): Promise<Claim[]>;
  onRemoveWorktree(workspace: WorkspaceRef, request: UnheldRemovalRequest): Promise<IntentOutcome>;
  /** The "+ Team" door of a folder or a worktree on the open page. */
  onNewTeam(workspace: WorkspaceRef, start: PlaceStart): void;
  /** Its form stands over this window. */
  teamFormOpen: boolean;
  /** Open the form of a team's next working directory over this window: why it
   * did not open, or null. `onDone` comes once it is answered without a refusal,
   * `watched` while the form still stood. */
  onChangeTeamDirectory(workspace: WorkspaceRef, teamId: string, onDone: (watched: boolean) => void): string | null;
  /** Open a team a worktree belongs to — its workspace brought on screen. */
  onOpenTeam(wsId: string, teamId: string): void;
  creationOpen: boolean;
  onNewProject(): void;
  onClose(): void;
  /** Whether the window may close itself now (no transaction over it). */
  canClose: boolean;
}

/**
 * Projects: every workspace — the ones in the strip and the
 * archived ones — on the left, the picked one's page on the right. Draws
 * what `workspacesWindowView` decides, with a separate lifetime for each
 * project's page.
 */
export function WorkspacesDialog({
  workspaces,
  activeId,
  focus,
  onFocus,
  onRestore,
  onArchive,
  onCloseWorkspace,
  onUpdate,
  onAddFolder,
  folderUsage,
  onDetachFolder,
  previewFolderChange,
  onChangeFolder,
  pickFolder,
  inspectRepo,
  listWorktrees,
  claimsOn,
  onRemoveWorktree,
  onNewTeam,
  teamFormOpen,
  onChangeTeamDirectory,
  onOpenTeam,
  creationOpen,
  onNewProject,
  onClose,
  canClose,
}: WorkspacesDialogProps) {
  const [query, setQuery] = useState("");
  // The page asks its own question before a worktree goes: Esc over it cancels
  // the question, not the window.
  const surface = useRef<HTMLDivElement>(null);
  const newProject = useRef<HTMLButtonElement>(null);
  const wasCreating = useRef(false);
  useLayoutEffect(() => {
    if (wasCreating.current && !creationOpen) newProject.current?.focus();
    wasCreating.current = creationOpen;
  }, [creationOpen]);
  useEscape(onClose, canClose && !creationOpen, surface);
  const view = workspacesWindowView({ workspaces, activeId, query, focus, now: Date.now() });
  const page = view.page;
  return (
    <ModalOverlay>
      <div
        ref={surface}
        className="form settings workspaces"
        role="dialog"
        aria-modal="true"
        aria-label={WORKSPACES_WORDS.title}
      >
        <div className="settings__head">
          <h2 className="form__title settings__title">{WORKSPACES_WORDS.title}</h2>
          <CloseButton label={WORKSPACES_WORDS.close} onClick={onClose} autoFocus />
        </div>
        <div className="settings__body workspaces__body">
          <nav className="settings__nav workspaces__list" aria-label={WORKSPACES_WORDS.title}>
            <input
              className="form__input workspaces__search"
              type="search"
              placeholder={WORKSPACES_WORDS.search}
              aria-label={WORKSPACES_WORDS.search}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            <Button className="workspaces__new-project" variant="ghost" size="sm" ref={newProject} onClick={onNewProject}>
              {WORKSPACES_WORDS.newProject}
            </Button>
            <div className="workspaces__groups">
              <ListGroup group={view.inStrip} onPick={onFocus} />
              <ListGroup group={view.archived} onPick={onFocus} />
              {view.noMatch && <span className="settings__hint workspaces__none">{WORKSPACES_WORDS.noMatch}</span>}
            </div>
          </nav>
          <section className="workspaces__page">
            {page && (
              <Page
                // A page per workspace: what one was being typed into is not
                // carried onto the next.
                key={page.workspace.instance}
                page={page}
                onRestore={onRestore}
                onArchive={onArchive}
                onCloseWorkspace={onCloseWorkspace}
                onUpdate={onUpdate}
                pickFolder={pickFolder}
                onClose={onClose}
              >
                <ProjectDirectories
                  page={page}
                  workspaces={workspaces}
                  pickFolder={pickFolder}
                  onAddFolder={onAddFolder}
                  folderUsage={folderUsage}
                  onDetachFolder={onDetachFolder}
                  previewFolderChange={previewFolderChange}
                  onChangeFolder={onChangeFolder}
                  inspectRepo={inspectRepo}
                  listWorktrees={listWorktrees}
                  claimsOn={claimsOn}
                  onRemoveWorktree={onRemoveWorktree}
                  onNewTeam={onNewTeam}
                  teamFormOpen={teamFormOpen}
                  onChangeTeamDirectory={onChangeTeamDirectory}
                  onOpenTeam={onOpenTeam}
                />
              </Page>
            )}
          </section>
        </div>
      </div>
    </ModalOverlay>
  );
}

type ProjectDirectoriesProps = ProjectFolderChangeDoors & Pick<WorkspacesDialogProps,
  "workspaces" | "onAddFolder" | "folderUsage" | "onDetachFolder"
  | "inspectRepo" | "listWorktrees" | "claimsOn" | "onRemoveWorktree" | "onNewTeam" | "teamFormOpen" | "onChangeTeamDirectory" | "onOpenTeam"
> & { page: WorkspacePageView };

type FolderInquiry = {
  project: WorkspaceRef;
  folder: ProjectFolderRow;
  opener: HTMLButtonElement;
} & FolderDialogState;

function ProjectDirectories({
  page,
  workspaces,
  pickFolder,
  onAddFolder,
  folderUsage,
  onDetachFolder,
  previewFolderChange,
  onChangeFolder,
  inspectRepo,
  listWorktrees,
  claimsOn,
  onRemoveWorktree,
  onNewTeam,
  teamFormOpen,
  onChangeTeamDirectory,
  onOpenTeam,
}: ProjectDirectoriesProps) {
  const { workspace } = page;
  // The dialog survives checkout-list refreshes while its workspace page is open.
  const [inquiry, setInquiry] = useState<FolderInquiry | null>(null);
  /** The words of the last act, or the team it moved. */
  const [notice, setNotice] = useState<string | { movedTeam: string } | null>(null);
  const said = notice === null || typeof notice === "string" ? notice : teamDirectoryNotice(workspace, notice.movedTeam);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const [worktreesRevision, setWorktreesRevision] = useState(0);
  const [teamDoors] = useState<TeamDoors>(() => new Map());
  const foldersHeading = useRef<HTMLHeadingElement>(null);
  /** A team is named, not its button: its row can move to another folder. */
  const restoreFocus = useRef<HTMLElement | { team: string } | null>(null);
  const submitted = useRef<FolderInquiry | null>(null);
  const view = inquiry && folderDialogView(workspace, inquiry.folder, inquiry);
  const openTeam = page.fields.editable ? (teamId: string) => onOpenTeam(page.id, teamId) : undefined;
  const change = useProjectFolderChange(workspace, foldersHeading, setNotice, { pickFolder, previewFolderChange, onChangeFolder });

  useLayoutEffect(() => {
    const opener = restoreFocus.current;
    if (inquiry || teamFormOpen || !opener) return;
    if (!(opener instanceof HTMLElement)) {
      const team = findTeam(workspace, opener.team);
      const folder = team ? recordedFolder(team) : null;
      if (folder !== null && collapsed.has(folder)) {
        // Its row is folded away. Come back once it is shown.
        setCollapsed((previous) => new Set([...previous].filter((id) => id !== folder)));
        return;
      }
      restoreFocus.current = null;
      const door = teamDoors.get(opener.team) ?? foldersHeading.current;
      // Scrolled to: the folder it went to may be out of sight.
      if (!isBehindModalLayer(door)) door?.focus();
      return;
    }
    restoreFocus.current = null;
    const target = opener.isConnected ? opener : foldersHeading.current;
    if (!isBehindModalLayer(target)) target?.focus({ preventScroll: true });
  }, [inquiry, teamFormOpen, collapsed, workspace, teamDoors]);

  function toggle(folderId: string) {
    setCollapsed((previous) => {
      const next = new Set(previous);
      if (!next.delete(folderId)) next.add(folderId);
      return next;
    });
  }

  function changeDirectory(teamId: string) {
    if (inquiry || change.view) return;
    const refusal = onChangeTeamDirectory({ id: workspace.id, instance: workspace.instance }, teamId, (watched) => {
      setWorktreesRevision((n) => n + 1);
      if (watched) setNotice({ movedTeam: teamId });
    });
    setNotice(refusal);
    if (refusal === null) restoreFocus.current = { team: teamId };
  }

  function newTeam(start: PlaceStart, opener: HTMLButtonElement) {
    if (inquiry || change.view) return;
    restoreFocus.current = opener;
    onNewTeam({ id: workspace.id, instance: workspace.instance }, start);
  }

  async function check(kind: FolderInquiry["kind"], folder: ProjectFolderRow, opener: HTMLButtonElement) {
    const project = { id: workspace.id, instance: workspace.instance };
    const request: FolderInquiry = { kind, project, folder, opener, state: { kind: "checking" } };
    setInquiry(request);
    if (kind === "remove") setNotice(null);
    let state: FolderCheckState;
    try {
      state = { kind: "checked", usage: await folderUsage(project, folder.id) };
    } catch {
      state = { kind: "checkFailed" };
    }
    setInquiry((current) => current === request ? { ...request, state } : current);
  }

  function close(focusTarget: HTMLElement | null) {
    restoreFocus.current = focusTarget;
    submitted.current = null;
    setInquiry(null);
  }

  async function confirm() {
    if (inquiry?.kind !== "remove" || !view?.confirm || submitted.current === inquiry) return;
    submitted.current = inquiry;
    const { project, folder } = inquiry;
    setInquiry({ ...inquiry, state: { kind: "removing" } });
    try {
      const outcome = await onDetachFolder(project, folder.id);
      if (outcome.kind === "accepted") {
        setNotice(WORKSPACES_WORDS.folderRemoved(folder.path));
        close(foldersHeading.current);
      } else {
        setInquiry({ ...inquiry, state: { kind: "refused", outcome } });
      }
    } catch {
      setInquiry({ ...inquiry, state: { kind: "removeFailed" } });
    }
  }

  return (
    <div className="workspaces__directories">
      <div className="workspaces__folder-toolbar workspaces__sec">
        <h4 ref={foldersHeading} tabIndex={-1}>
          {WORKSPACES_WORDS.folders}
          <span className="workspaces__count">{page.folderCount}</span>
        </h4>
        {page.fields.editable && (
          <ProjectFolderAdd workspace={workspace} pickFolder={pickFolder} onAddFolder={onAddFolder} />
        )}
        {said && <span className="settings__hint workspaces__folder-feedback" role="status">{said}</span>}
        {page.emptyFoldersHint && <p className="settings__hint workspaces__folder-feedback">{page.emptyFoldersHint}</p>}
      </div>
      <WorktreesSection
        workspace={workspace}
        workspaces={workspaces}
        listWorktrees={listWorktrees}
        claimsOn={claimsOn}
        onRemove={(request) => onRemoveWorktree(workspace, request)}
        onNewTeam={newTeam}
        onOpenTeam={onOpenTeam}
        revision={worktreesRevision}
        renderFolders={(linked) => (
          <ProjectFolderGroups
            groups={projectFolderGroups(workspace, linked)}
            inspectRepo={inspectRepo}
            collapsed={collapsed}
            onToggle={toggle}
            teamDoors={teamDoors}
            onChangeDirectory={page.fields.editable ? changeDirectory : null}
            onOpenTeam={openTeam ?? null}
            onChange={page.fields.editable ? (folder, opener) => {
              if (!inquiry) change.open(folder, opener);
            } : null}
            onSavedSessions={(folder, opener) => {
              if (!inquiry && !change.view) void check("saved", folder, opener);
            }}
            onNewTeam={page.fields.editable ? (folder, opener) => newTeam({ folderId: folder.id, tree: null }, opener) : null}
            onRemove={offersFolderRemoval(workspace) ? (folder, opener) => {
              if (!inquiry && !change.view) void check("remove", folder, opener);
            } : null}
          />
        )}
      />
      {change.view && (
        <ProjectFolderChangeDialog
          view={change.view}
          onChoose={change.choose}
          onDismiss={change.dismiss}
          onConfirm={change.confirm}
        />
      )}
      {inquiry && view && (
        <ProjectFolderUsageDialog
          path={inquiry.folder.path}
          view={view}
          onDismiss={() => { if (!view.busy && submitted.current !== inquiry) close(inquiry.opener); }}
          onRetry={() => void check(inquiry.kind, inquiry.folder, inquiry.opener)}
          removal={inquiry.kind === "remove" ? {
            worktrees: inquiry.folder.worktrees,
            onConfirm: () => void confirm(),
          } : undefined}
          onOpenTeam={inquiry.kind === "saved" && openTeam ? (teamId) => {
            close(null);
            openTeam(teamId);
          } : undefined}
        />
      )}
    </div>
  );
}

function ListGroup({ group, onPick }: { group: WorkspaceListGroup; onPick(wsId: string): void }) {
  return (
    <>
      <span className="workspaces__group">
        <span className="settings__nav-group-label">{group.label}</span>
        <span className="workspaces__group-count">{group.count}</span>
      </span>
      {group.rows.map((row) => (
        <button
          key={row.id}
          type="button"
          className={`workspaces__row${row.selected ? " workspaces__row--on" : ""}`}
          aria-current={row.selected || undefined}
          // The full name, where the row cuts it short.
          title={row.name}
          onClick={() => onPick(row.id)}
        >
          <span className="workspaces__tile" aria-hidden>
            {row.initials}
          </span>
          <span className="workspaces__row-name">{row.name}</span>
          <span className="workspaces__row-meta">{row.meta}</span>
        </button>
      ))}
    </>
  );
}

function Page({
  page,
  onRestore,
  onArchive,
  onCloseWorkspace,
  onUpdate,
  pickFolder,
  onClose,
  children,
}: {
  children?: ReactNode;
  page: WorkspacePageView;
  onRestore(wsId: string): void;
  onArchive(wsId: string): void;
  onCloseWorkspace(wsId: string): void;
  onUpdate(workspace: Workspace, patch: WorkspacePatch): Promise<IntentOutcome>;
  pickFolder(title: string): Promise<string | null>;
  onClose(): void;
}) {
  const { state, acts, fields } = page;
  /** What the last edit was refused for, until the next one. */
  const [refusal, setRefusal] = useState<string | null>(null);
  const update = (patch: WorkspacePatch) => {
    void onUpdate(page.workspace, patch).then((outcome) => setRefusal(intentOutcomeText(outcome)));
  };
  return (
    <>
      {/* The page's content scrolls; its acts stay put beneath it. */}
      <div className="settings__section workspaces__pane">
        <header className="workspaces__head">
          <span className="workspaces__tile workspaces__tile--big" aria-hidden>
            {page.initials}
          </span>
          <div className="workspaces__title">
            <h3>{page.name}</h3>
            <span className="workspaces__facts">{page.facts}</span>
          </div>
        </header>
        {state.kind !== "in-use" && (
          <div className="workspaces__banner" role="status">
            <span className="workspaces__banner-text">
              <b>{state.banner}</b> {WORKSPACES_WORDS.restoreNote}
              {state.kind === "archived" && state.owed && <span className="workspaces__owed">{state.owed}</span>}
            </span>
          </div>
        )}
        {children}
        <section className="workspaces__sec">
          <h4>{WORKSPACES_WORDS.identity}</h4>
          <label className="workspaces__field">
            <span className="form__label">{WORKSPACES_WORDS.name}</span>
            <input
              // Re-seeded when the name changes elsewhere (the crumb, a command).
              key={fields.name}
              className="form__input"
              defaultValue={fields.name}
              readOnly={!fields.editable}
              aria-label={WORKSPACES_WORDS.name}
              onBlur={(event) => {
                if (fields.editable && event.currentTarget.value !== fields.name) {
                  update({ name: event.currentTarget.value });
                  event.currentTarget.value = fields.name;
                }
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") event.currentTarget.blur();
              }}
            />
          </label>
          <label className="workspaces__field">
            <span className="form__label">{WORKSPACES_WORDS.mark}</span>
            <input
              key={fields.mark}
              className="form__input workspaces__letters"
              defaultValue={fields.mark}
              // What it says now when the person chose nothing.
              placeholder={page.initials}
              readOnly={!fields.editable}
              aria-label={WORKSPACES_WORDS.mark}
              onBlur={(event) => {
                if (fields.editable && event.currentTarget.value !== fields.mark) {
                  update({ mark: event.currentTarget.value });
                  event.currentTarget.value = fields.mark;
                }
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") event.currentTarget.blur();
              }}
            />
            <span className="settings__hint">{WORKSPACES_WORDS.markHint}</span>
          </label>
        </section>
        <section className="workspaces__sec">
          <h4>{WORKSPACES_WORDS.worktreeFolder}</h4>
          <div className="workspaces__field">
            <div className="form__dir">
              <span className={`form__dir-path${fields.worktreeBaseDir ? "" : " form__dir-path--empty"}`}>
                <span>{fields.worktreeBaseDir ?? WORKSPACES_WORDS.noWorktreeFolder}</span>
              </span>
              {fields.editable && (
                <>
                  <button
                    type="button"
                    className="form__dir-btn"
                    aria-label={WORKSPACES_WORDS.chooseWorktreeFolder}
                    onClick={() => void pickFolder(WORKSPACES_WORDS.chooseWorktreeFolder).then((worktreeBaseDir) => {
                      if (worktreeBaseDir !== null) update({ worktreeBaseDir });
                    })}
                  >
                    {WORKSPACES_WORDS.choose}
                  </button>
                  {fields.worktreeBaseDir !== null && (
                    <button type="button" className="form__dir-btn" onClick={() => update({ worktreeBaseDir: "" })}>
                      {WORKSPACES_WORDS.clear}
                    </button>
                  )}
                </>
              )}
            </div>
            <span className="settings__hint">{WORKSPACES_WORDS.worktreeFolderHint}</span>
          </div>
          {!fields.editable && <span className="settings__hint">{WORKSPACES_WORDS.readOnly}</span>}
          {refusal && (
            <span className="settings__hint settings__hint--warn" role="alert">
              {refusal}
            </span>
          )}
        </section>
      </div>
      <footer className="workspaces__foot">
        {/* Why Close is refused, on a line of its own above the buttons. */}
        {acts.close.refusal && <span className="settings__hint workspaces__refusal">{acts.close.refusal}</span>}
        <div className="workspaces__foot-row">
          {/* The project's acts, kept apart from the window's Done. */}
          <div className="workspaces__foot-acts">
            <button
              type="button"
              className="btn-destructive"
              disabled={acts.close.disabled}
              title={acts.close.refusal}
              onClick={() => onCloseWorkspace(page.id)}
            >
              {WORKSPACES_WORDS.closeWorkspace}
            </button>
            {/* Restore where an archive's page has Archive: one place for the
                act that moves a workspace in or out of the strip. */}
            {acts.restore && (
              <Button variant="secondary" onClick={() => onRestore(page.id)}>
                {WORKSPACES_WORDS.restore}
              </Button>
            )}
            {acts.archive && (
              <Button variant="secondary" onClick={() => onArchive(page.id)}>
                {WORKSPACES_WORDS.archive}
              </Button>
            )}
          </div>
          <Button onClick={onClose}>{WORKSPACES_WORDS.done}</Button>
        </div>
      </footer>
    </>
  );
}
