import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { findTeam, type RepoCheckout, type UnheldRemovalRequest, type Project } from "../../domain/deck";
import { intentOutcomeText } from "../../presentation/lifecycleWords";
import type { FolderUsage } from "../../ipc/generated/lifecycle/FolderUsage";
import type { ProjectPatch } from "../../ipc/generated/lifecycle/ProjectPatch";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import type { ProjectRef } from "../../domain/projectInstance";
import {
  PROJECTS_WORDS,
  offersFolderRemoval,
  projectFolderGroups,
  recordedFolder,
  teamDirectoryNotice,
  projectsWindowView,
  type FolderGitInfo,
  type ProjectListGroup,
  type ProjectPageView,
} from "../../presentation/projectsWindowView";
import type { PlaceStart } from "../../presentation/newTeamPlace";
import { Button } from "../../ui/Button";
import { CloseButton } from "../../ui/CloseButton";
import { ModalOverlay } from "../../ui/ModalOverlay";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { useEscape } from "../../ui/useEscape";
import { ProjectFolderAdd, ProjectFolderGroups, useProjectFolderAdd, type TeamDoors } from "./ProjectFolders";
import { ProjectFolderChangeDialog } from "./ProjectFolderChangeDialog";
import { ProjectFolderUsageDialog } from "./ProjectFolderUsageDialog";
import { WorktreesSection } from "./WorktreesSection";
import { useFolderInquiry } from "./useFolderInquiry";
import { useProjectFolderChange, type ProjectFolderChangeDoors } from "./useProjectFolderChange";

export interface ProjectsDialogProps extends ProjectFolderChangeDoors {
  projects: Project[];
  activeId: string;
  /** The project whose page is open, when one was picked or named. */
  focus: string | null;
  onFocus(projectId: string): void;
  onRestore(projectId: string): void;
  onArchive(projectId: string): void;
  onCloseProject(projectId: string): void;
  /** Edit the page's project; the domain's answer comes back. */
  onUpdate(project: Project, patch: ProjectPatch): Promise<IntentOutcome>;
  onAddFolder(project: ProjectRef, path: string): Promise<IntentOutcome>;
  folderUsage(project: ProjectRef, folderId: string): Promise<FolderUsage>;
  onDetachFolder(project: ProjectRef, folderId: string): Promise<IntentOutcome>;
  inspectRepo(path: string): Promise<FolderGitInfo>;
  listWorktrees(repo: string): Promise<RepoCheckout[]>;
  /** What the lifecycle says holds a folder. */
  claimsOn(path: string): Promise<Claim[]>;
  onRemoveWorktree(project: ProjectRef, request: UnheldRemovalRequest): Promise<IntentOutcome>;
  /** The "+ Team" door of a folder or a worktree on the open page. */
  onNewTeam(project: ProjectRef, start: PlaceStart): void;
  /** Its form stands over this window. */
  teamFormOpen: boolean;
  /** Open the form of a team's next working directory over this window: why it
   * did not open, or null. `onDone` comes once it is answered without a refusal,
   * `watched` while the form still stood. */
  onChangeTeamDirectory(project: ProjectRef, teamId: string, onDone: (watched: boolean) => void): string | null;
  /** Open a team a worktree belongs to — its project brought on screen. */
  onOpenTeam(projectId: string, teamId: string): void;
  creationOpen: boolean;
  onNewProject(): void;
  onClose(): void;
  /** Whether the window may close itself now (no transaction over it). */
  canClose: boolean;
}

/**
 * Projects: every project — the ones in the strip and the
 * archived ones — on the left, the picked one's page on the right. Draws
 * what `projectsWindowView` decides, with a separate lifetime for each
 * project's page.
 */
export function ProjectsDialog({
  projects,
  activeId,
  focus,
  onFocus,
  onRestore,
  onArchive,
  onCloseProject,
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
}: ProjectsDialogProps) {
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
  const view = projectsWindowView({ projects, activeId, query, focus, now: Date.now() });
  const page = view.page;
  return (
    <ModalOverlay>
      <div
        ref={surface}
        className="form settings projects"
        role="dialog"
        aria-modal="true"
        aria-label={PROJECTS_WORDS.title}
      >
        <div className="settings__head">
          <h2 className="form__title settings__title">{PROJECTS_WORDS.title}</h2>
          <CloseButton label={PROJECTS_WORDS.close} onClick={onClose} autoFocus />
        </div>
        <div className="settings__body projects__body">
          <nav className="settings__nav projects__list" aria-label={PROJECTS_WORDS.title}>
            <input
              className="form__input projects__search"
              type="search"
              placeholder={PROJECTS_WORDS.search}
              aria-label={PROJECTS_WORDS.search}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            <Button className="projects__new-project" variant="ghost" size="sm" ref={newProject} onClick={onNewProject}>
              {PROJECTS_WORDS.newProject}
            </Button>
            <div className="projects__groups">
              <ListGroup group={view.inStrip} onPick={onFocus} />
              <ListGroup group={view.archived} onPick={onFocus} />
              {view.noMatch && <span className="settings__hint projects__none">{PROJECTS_WORDS.noMatch}</span>}
            </div>
          </nav>
          <section className="projects__page">
            {page && (
              <Page
                // A page per project: what one was being typed into is not
                // carried onto the next.
                key={page.project.instance}
                page={page}
                onRestore={onRestore}
                onArchive={onArchive}
                onCloseProject={onCloseProject}
                onUpdate={onUpdate}
                pickFolder={pickFolder}
                onClose={onClose}
              >
                <ProjectDirectories
                  page={page}
                  projects={projects}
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

type ProjectDirectoriesProps = ProjectFolderChangeDoors & Pick<ProjectsDialogProps,
  "projects" | "onAddFolder" | "folderUsage" | "onDetachFolder"
  | "inspectRepo" | "listWorktrees" | "claimsOn" | "onRemoveWorktree" | "onNewTeam" | "teamFormOpen" | "onChangeTeamDirectory" | "onOpenTeam"
> & { page: ProjectPageView };

function ProjectDirectories({
  page,
  projects,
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
  const { project } = page;
  /** The words of the last act, or the team it moved. */
  const [notice, setNotice] = useState<string | { movedTeam: string } | null>(null);
  const said = notice === null || typeof notice === "string" ? notice : teamDirectoryNotice(project, notice.movedTeam);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const [worktreesRevision, setWorktreesRevision] = useState(0);
  const [teamDoors] = useState<TeamDoors>(() => new Map());
  const foldersHeading = useRef<HTMLHeadingElement>(null);
  /** A team is named, not its button: its row can move to another folder. */
  const restoreFocus = useRef<HTMLElement | { team: string } | null>(null);
  // The dialog survives checkout-list refreshes while its project page is open.
  const inquiry = useFolderInquiry({ project, folderUsage, onDetachFolder }, {
    removed: (folder) => {
      setNotice(PROJECTS_WORDS.folderRemoved(folder.path));
      restoreFocus.current = foldersHeading.current;
    },
    dismissed: (opener) => {
      restoreFocus.current = opener;
    },
  });
  const openTeam = page.fields.editable ? (teamId: string) => onOpenTeam(page.id, teamId) : undefined;
  const adding = useProjectFolderAdd(project, pickFolder, onAddFolder);
  const change = useProjectFolderChange(project, foldersHeading, setNotice, { pickFolder, previewFolderChange, onChangeFolder });

  useLayoutEffect(() => {
    const opener = restoreFocus.current;
    if (inquiry.open || teamFormOpen || !opener) return;
    if (!(opener instanceof HTMLElement)) {
      const team = findTeam(project, opener.team);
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
  }, [inquiry.open, teamFormOpen, collapsed, project, teamDoors]);

  function toggle(folderId: string) {
    setCollapsed((previous) => {
      const next = new Set(previous);
      if (!next.delete(folderId)) next.add(folderId);
      return next;
    });
  }

  function changeDirectory(teamId: string) {
    if (inquiry.open || change.view) return;
    const refusal = onChangeTeamDirectory({ id: project.id, instance: project.instance }, teamId, (watched) => {
      setWorktreesRevision((n) => n + 1);
      if (watched) setNotice({ movedTeam: teamId });
    });
    setNotice(refusal);
    if (refusal === null) restoreFocus.current = { team: teamId };
  }

  function newTeam(start: PlaceStart, opener: HTMLButtonElement) {
    if (inquiry.open || change.view) return;
    restoreFocus.current = opener;
    onNewTeam({ id: project.id, instance: project.instance }, start);
  }

  return (
    <div className="projects__directories">
      <div className="projects__folder-toolbar projects__sec">
        <h4 ref={foldersHeading} tabIndex={-1}>
          {PROJECTS_WORDS.folders}
          <span className="projects__count">{page.folderCount}</span>
        </h4>
        {page.fields.editable && (
          <ProjectFolderAdd buttonRef={adding.button} view={adding.view} onAdd={adding.add} />
        )}
        {said && <span className="settings__hint projects__folder-feedback" role="status">{said}</span>}
        {/* Gone once the chosen folder has its row, so nothing moves at the answer. */}
        {page.emptyFoldersHint && !adding.view.chosen && <p className="settings__hint projects__folder-feedback">{page.emptyFoldersHint}</p>}
      </div>
      <WorktreesSection
        project={project}
        projects={projects}
        listWorktrees={listWorktrees}
        claimsOn={claimsOn}
        onRemove={(request) => onRemoveWorktree(project, request)}
        onNewTeam={newTeam}
        onOpenTeam={onOpenTeam}
        revision={worktreesRevision}
        renderFolders={(linked) => (
          <ProjectFolderGroups
            groups={projectFolderGroups(project, linked)}
            chosen={adding.view.chosen}
            inspectRepo={inspectRepo}
            collapsed={collapsed}
            onToggle={toggle}
            teamDoors={teamDoors}
            onChangeDirectory={page.fields.editable ? changeDirectory : null}
            onOpenTeam={openTeam ?? null}
            onChange={page.fields.editable ? (folder, opener) => {
              if (!inquiry.open) change.open(folder, opener);
            } : null}
            onSavedSessions={(folder, opener) => {
              if (!inquiry.open && !change.view) inquiry.check("saved", folder, opener);
            }}
            onNewTeam={page.fields.editable ? (folder, opener) => newTeam({ folderId: folder.id, tree: null }, opener) : null}
            onRemove={offersFolderRemoval(project) ? (folder, opener) => {
              if (inquiry.open || change.view) return;
              setNotice(null);
              inquiry.check("remove", folder, opener);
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
      {inquiry.dialog && (
        <ProjectFolderUsageDialog
          {...inquiry.dialog}
          onOpenTeam={inquiry.dialog.kind === "saved" && openTeam ? (teamId) => {
            inquiry.close();
            restoreFocus.current = null;
            openTeam(teamId);
          } : undefined}
        />
      )}
    </div>
  );
}

function ListGroup({ group, onPick }: { group: ProjectListGroup; onPick(projectId: string): void }) {
  return (
    <>
      <span className="projects__group">
        <span className="settings__nav-group-label">{group.label}</span>
        <span className="projects__group-count">{group.count}</span>
      </span>
      {group.rows.map((row) => (
        <button
          key={row.id}
          type="button"
          className={`projects__row${row.selected ? " projects__row--on" : ""}`}
          aria-current={row.selected || undefined}
          // The full name, where the row cuts it short.
          title={row.name}
          onClick={() => onPick(row.id)}
        >
          <span className="projects__tile" aria-hidden>
            {row.initials}
          </span>
          <span className="projects__row-name">{row.name}</span>
          <span className="projects__row-meta">{row.meta}</span>
        </button>
      ))}
    </>
  );
}

function Page({
  page,
  onRestore,
  onArchive,
  onCloseProject,
  onUpdate,
  pickFolder,
  onClose,
  children,
}: {
  children?: ReactNode;
  page: ProjectPageView;
  onRestore(projectId: string): void;
  onArchive(projectId: string): void;
  onCloseProject(projectId: string): void;
  onUpdate(project: Project, patch: ProjectPatch): Promise<IntentOutcome>;
  pickFolder(title: string): Promise<string | null>;
  onClose(): void;
}) {
  const { state, acts, fields } = page;
  /** What the last edit was refused for, until the next one. */
  const [refusal, setRefusal] = useState<string | null>(null);
  const update = (patch: ProjectPatch) => {
    void onUpdate(page.project, patch).then((outcome) => setRefusal(intentOutcomeText(outcome)));
  };
  return (
    <>
      {/* The page's content scrolls; its acts stay put beneath it. */}
      <div className="settings__section projects__pane">
        <header className="projects__head">
          <span className="projects__tile projects__tile--big" aria-hidden>
            {page.initials}
          </span>
          <div className="projects__title">
            <h3>{page.name}</h3>
            <span className="projects__facts">{page.facts}</span>
          </div>
        </header>
        {state.kind !== "in-use" && (
          <div className="projects__banner" role="status">
            <span className="projects__banner-text">
              <b>{state.banner}</b> {PROJECTS_WORDS.restoreNote}
              {state.kind === "archived" && state.owed && <span className="projects__owed">{state.owed}</span>}
            </span>
          </div>
        )}
        {children}
        <section className="projects__sec">
          <h4>{PROJECTS_WORDS.identity}</h4>
          <label className="projects__field">
            <span className="form__label">{PROJECTS_WORDS.name}</span>
            <input
              // Re-seeded when the name changes elsewhere (the crumb, a command).
              key={fields.name}
              className="form__input"
              defaultValue={fields.name}
              readOnly={!fields.editable}
              aria-label={PROJECTS_WORDS.name}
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
          <label className="projects__field">
            <span className="form__label">{PROJECTS_WORDS.mark}</span>
            <input
              key={fields.mark}
              className="form__input projects__letters"
              defaultValue={fields.mark}
              // What it says now when the person chose nothing.
              placeholder={page.initials}
              readOnly={!fields.editable}
              aria-label={PROJECTS_WORDS.mark}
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
            <span className="settings__hint">{PROJECTS_WORDS.markHint}</span>
          </label>
        </section>
        <section className="projects__sec">
          <h4>{PROJECTS_WORDS.worktreeFolder}</h4>
          <div className="projects__field">
            <div className="form__dir">
              <span className={`form__dir-path${fields.worktreeBaseDir ? "" : " form__dir-path--empty"}`}>
                <span>{fields.worktreeBaseDir ?? PROJECTS_WORDS.noWorktreeFolder}</span>
              </span>
              {fields.editable && (
                <>
                  <button
                    type="button"
                    className="form__dir-btn"
                    aria-label={PROJECTS_WORDS.chooseWorktreeFolder}
                    onClick={() => void pickFolder(PROJECTS_WORDS.chooseWorktreeFolder).then((worktreeBaseDir) => {
                      if (worktreeBaseDir !== null) update({ worktreeBaseDir });
                    })}
                  >
                    {PROJECTS_WORDS.choose}
                  </button>
                  {fields.worktreeBaseDir !== null && (
                    <button type="button" className="form__dir-btn" onClick={() => update({ worktreeBaseDir: "" })}>
                      {PROJECTS_WORDS.clear}
                    </button>
                  )}
                </>
              )}
            </div>
            <span className="settings__hint">{PROJECTS_WORDS.worktreeFolderHint}</span>
          </div>
          {!fields.editable && <span className="settings__hint">{PROJECTS_WORDS.readOnly}</span>}
          {refusal && (
            <span className="settings__hint settings__hint--warn" role="alert">
              {refusal}
            </span>
          )}
        </section>
      </div>
      <footer className="projects__foot">
        {/* Why Close is refused, on a line of its own above the buttons. */}
        {acts.close.refusal && <span className="settings__hint projects__refusal">{acts.close.refusal}</span>}
        <div className="projects__foot-row">
          {/* The project's acts, kept apart from the window's Done. */}
          <div className="projects__foot-acts">
            <button
              type="button"
              className="btn-destructive"
              disabled={acts.close.disabled}
              title={acts.close.refusal}
              onClick={() => onCloseProject(page.id)}
            >
              {PROJECTS_WORDS.closeProject}
            </button>
            {/* Restore where an archive's page has Archive: one place for the
                act that moves a project in or out of the strip. */}
            {acts.restore && (
              <Button variant="secondary" onClick={() => onRestore(page.id)}>
                {PROJECTS_WORDS.restore}
              </Button>
            )}
            {acts.archive && (
              <Button variant="secondary" onClick={() => onArchive(page.id)}>
                {PROJECTS_WORDS.archive}
              </Button>
            )}
          </div>
          <Button onClick={onClose}>{PROJECTS_WORDS.done}</Button>
        </div>
      </footer>
    </>
  );
}
