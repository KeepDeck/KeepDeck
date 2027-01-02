import { useLayoutEffect, useState, type ReactNode } from "react";
import type { ProjectFolder, RepoCheckout, UnheldRemovalRequest, Workspace } from "../../domain/deck";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import {
  unheldRemovalWords,
  WORKTREE_WORDS,
  worktreeRemovalConfirm,
  worktreeTableView,
  type ListedWorktree,
  type WorktreeRemovalConfirm,
} from "../../presentation/worktreeTableView";
import type { PlaceStart } from "../../presentation/newTeamPlace";
import { GitBranchIcon } from "@keepdeck/ui-kit/icons";
import { Chip } from "@keepdeck/ui-kit/Chip";
import { Button } from "../../ui/Button";
import { ConfirmDialog } from "../../ui/ConfirmDialog";

export interface WorktreesSectionProps {
  workspace: Workspace;
  workspaces: readonly Workspace[];
  /** Linked checkouts for one source folder. */
  listWorktrees(repo: string): Promise<RepoCheckout[]>;
  /** What the lifecycle says holds a folder. */
  claimsOn(path: string): Promise<Claim[]>;
  onRemove(request: UnheldRemovalRequest): Promise<IntentOutcome>;
  /** The form of a new team, opened on a row's worktree. */
  onNewTeam(start: PlaceStart, opener: HTMLButtonElement): void;
  /** Open the team a checkout belongs to. */
  onOpenTeam(wsId: string, teamId: string): void;
  /** The list is read again when this changes. */
  revision?: number;
  /** Folder groups use the same sourced checkout listing as the table. */
  renderFolders?(linked: readonly ListedWorktree[]): ReactNode;
}

export function WorktreesSection(props: WorktreesSectionProps) {
  const { workspace } = props;
  // One lifetime per project: switching away and back mounts a fresh list.
  return <ProjectWorktrees key={JSON.stringify([workspace.id, workspace.instance])} {...props} />;
}

/** What one source folder listed, and whether it is being read again. */
interface SourceListing {
  rows: ListedWorktree[] | "unavailable";
  stale: boolean;
}

/** A listing belongs to a folder at a path: either one changing makes it
 * another folder's. */
const bindingOf = ({ id, path }: ProjectFolder) => JSON.stringify([id, path]);
const bindingsOf = (folders: readonly ProjectFolder[]) => JSON.stringify(folders.map(bindingOf));

function ProjectWorktrees({
  workspace,
  workspaces,
  listWorktrees,
  claimsOn,
  onRemove,
  onNewTeam,
  onOpenTeam,
  revision,
  renderFolders,
}: WorktreesSectionProps) {
  const [folders, setFolders] = useState(workspace.folders);
  const [listings, setListings] = useState<ReadonlyMap<string, SourceListing>>(() => new Map());
  const [reads, setReads] = useState(0);
  const [confirm, setConfirm] = useState<(WorktreeRemovalConfirm & { binding: string }) | null>(null);
  const [said, setSaid] = useState<{ binding: string; text: string } | null>(null);

  if (bindingsOf(folders) !== bindingsOf(workspace.folders)) setFolders(workspace.folders);
  // A question or an answer about a folder that has gone goes with it.
  const bound = new Set(folders.map(bindingOf));
  if (confirm && !bound.has(confirm.binding)) setConfirm(null);
  if (said && !bound.has(said.binding)) setSaid(null);

  // Before paint: rows about to be read again must not be acted on.
  useLayoutEffect(() => {
    let current = true;
    setListings((previous) => new Map(folders.map(bindingOf).flatMap((binding) => {
      const listing = previous.get(binding);
      return listing ? [[binding, { ...listing, stale: true }]] : [];
    })));
    for (const source of folders) {
      void (async () => {
        const checkouts = await listWorktrees(source.path).catch(() => null);
        if (!current) return;
        const rows = checkouts === null ? "unavailable" : await Promise.all(
          checkouts.map(async (checkout) => ({
            source,
            checkout,
            claims: await claimsOn(checkout.path).catch(() => null),
          })),
        );
        if (current) setListings((previous) => new Map(previous).set(bindingOf(source), { rows, stale: false }));
      })();
    }
    return () => {
      current = false;
    };
  }, [listWorktrees, claimsOn, folders, reads, revision]);

  const linked = folders.flatMap((source) => {
    const listing = listings.get(bindingOf(source));
    return !listing || listing.rows === "unavailable" ? [] : listing.rows.map((row) => ({ ...row, stale: listing.stale }));
  });
  const reading = folders.some((source) => listings.get(bindingOf(source))?.stale !== false);
  const table = worktreeTableView(linked, workspace, workspaces);

  const section = (
    <section className="workspaces__sec">
      <h4>
        {WORKTREE_WORDS.title}
        {table && <span className="workspaces__count">{table.rows.length}</span>}
        {/* In the heading's own line, so a read moves nothing below it. */}
        <span className="worktrees__reading" role="status">{reading ? WORKTREE_WORDS.loading : ""}</span>
      </h4>
      {folders.filter((source) => listings.get(bindingOf(source))?.rows === "unavailable").map((source) => (
        <div className="settings__hint" key={source.id}>{WORKTREE_WORDS.unavailable(source.path)}</div>
      ))}
      {table && (
        <table className="worktrees">
          <thead>
            <tr>
              <th>{WORKTREE_WORDS.columns.folder}</th>
              <th>{WORKTREE_WORDS.columns.branch}</th>
              <th>{WORKTREE_WORDS.columns.holder}</th>
              <th>{WORKTREE_WORDS.columns.state}</th>
              {table.acts && <th className="worktrees__acts-col" />}
            </tr>
          </thead>
          <tbody>
            {table.rows.map((row) => (
              <tr key={JSON.stringify([row.source.id, row.checkout.path])} className={row.holderKind === "free" ? "worktrees__row--free" : undefined}>
                <td className="worktrees__folder" title={row.folderTitle}>
                  {row.from !== null && <span className="worktrees__from">{row.from}</span>}
                  {row.folder}
                </td>
                <td title={row.branch}>
                  <span className={`worktrees__branch${row.detached ? " worktrees__branch--detached" : ""}`}>
                    {!row.detached && <GitBranchIcon />}
                    <span className="worktrees__branch-name">{row.branch}</span>
                  </span>
                </td>
                <td className={`worktrees__holder worktrees__holder--${row.holderKind}`} title={row.holder}>
                  {row.holder}
                </td>
                <td className="worktrees__state">
                  {row.stateKind === "changed" ? (
                    <Chip size="inline" tone="warn" label={row.state} />
                  ) : (
                    <span className="worktrees__quiet">{row.state}</span>
                  )}
                </td>
                {table.acts && (
                  <td className="worktrees__act">
                    {row.start && (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={row.stale}
                        label={WORKTREE_WORDS.newTeamLabel(row.checkout.path)}
                        onClick={(event) => onNewTeam({ folderId: row.source.id, tree: row.start }, event.currentTarget)}
                      >
                        {WORKTREE_WORDS.newTeam}
                      </Button>
                    )}
                    {row.team && (
                      <Button size="sm" variant="ghost" disabled={row.stale} onClick={() => row.team && onOpenTeam(row.team.wsId, row.team.teamId)}>
                        {WORKTREE_WORDS.openTeam}
                      </Button>
                    )}
                    {row.removable && (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={row.stale}
                        onClick={() => setConfirm({ ...worktreeRemovalConfirm(row, workspace, Date.now()), binding: bindingOf(row.source) })}
                      >
                        {WORKTREE_WORDS.remove}
                      </Button>
                    )}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {table?.removable && <span className="settings__hint">{WORKTREE_WORDS.hint}</span>}
      {said && (
        <span className="settings__hint" role="status">
          {said.text}
        </span>
      )}
      {confirm && (
        <ConfirmDialog
          title={confirm.title}
          message={confirm.message}
          confirmLabel={confirm.confirmLabel}
          cancelLabel="Cancel"
          destructive
          onCancel={() => setConfirm(null)}
          onConfirm={() => {
            const { request, binding } = confirm;
            setConfirm(null);
            void onRemove(request).then((outcome) => {
              setSaid({ binding, text: unheldRemovalWords(outcome, request.keepHeadAs) });
              setReads((n) => n + 1);
            });
          }}
        />
      )}
    </section>
  );
  return <>{renderFolders?.(linked)}{section}</>;
}
