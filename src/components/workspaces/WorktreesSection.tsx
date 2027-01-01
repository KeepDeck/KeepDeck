import { useEffect, useState, type ReactNode } from "react";
import type { ProjectFolder, RepoCheckout, UnheldRemovalRequest, Workspace } from "../../domain/deck";
import type { Claim, IntentOutcome } from "../../domain/lifecycle";
import {
  unheldRemovalWords,
  WORKTREE_WORDS,
  worktreeRemovalConfirm,
  worktreeSources,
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
  const sources = worktreeSources(workspace);
  // Give the list and its confirmations one lifetime for these bindings.
  // Switching away and back mounts a fresh list even when the paths match.
  const key = JSON.stringify([workspace.id, workspace.instance, sources.map(({ id, path }) => [id, path])]);
  return <WorktreesForSources key={key} {...props} sources={sources} />;
}

type SourceListing = ListedWorktree[] | "unavailable";

function WorktreesForSources({
  workspace,
  workspaces,
  sources,
  listWorktrees,
  claimsOn,
  onRemove,
  onNewTeam,
  onOpenTeam,
  revision,
  renderFolders,
}: WorktreesSectionProps & { sources: readonly ProjectFolder[] }) {
  const [folders] = useState(sources);
  const [listings, setListings] = useState<ReadonlyMap<string, SourceListing>>(() => new Map());
  const [reads, setReads] = useState(0);
  const [confirm, setConfirm] = useState<WorktreeRemovalConfirm | null>(null);
  const [said, setSaid] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    setListings(new Map());
    for (const source of folders) {
      void (async () => {
        const checkouts = await listWorktrees(source.path).catch(() => null);
        if (!current) return;
        const listing = checkouts === null ? "unavailable" : await Promise.all(
          checkouts.map(async (checkout) => ({
            source,
            checkout,
            claims: await claimsOn(checkout.path).catch(() => null),
          })),
        );
        if (current) setListings((previous) => new Map(previous).set(source.id, listing));
      })();
    }
    return () => {
      current = false;
    };
  }, [listWorktrees, claimsOn, folders, reads, revision]);

  const ready = folders.map((source) => listings.get(source.id)).filter((listing) => Array.isArray(listing));
  const linked = ready.flat();
  const table = worktreeTableView(linked, workspace, workspaces);

  const section = (
    <section className="workspaces__sec">
      <h4>
        {WORKTREE_WORDS.title}
        {table && <span className="workspaces__count">{table.rows.length}</span>}
      </h4>
      {listings.size < folders.length && <span className="settings__hint">{WORKTREE_WORDS.loading}</span>}
      {folders.filter((source) => listings.get(source.id) === "unavailable").map((source) => (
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
                        label={WORKTREE_WORDS.newTeamLabel(row.checkout.path)}
                        onClick={(event) => onNewTeam({ folderId: row.source.id, tree: row.start }, event.currentTarget)}
                      >
                        {WORKTREE_WORDS.newTeam}
                      </Button>
                    )}
                    {row.team && (
                      <Button size="sm" variant="ghost" onClick={() => row.team && onOpenTeam(row.team.wsId, row.team.teamId)}>
                        {WORKTREE_WORDS.openTeam}
                      </Button>
                    )}
                    {row.removable && (
                      <Button size="sm" variant="ghost" onClick={() => setConfirm(worktreeRemovalConfirm(row, workspace, Date.now()))}>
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
          {said}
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
            const { request } = confirm;
            setConfirm(null);
            void onRemove(request).then((outcome) => {
              setSaid(unheldRemovalWords(outcome, request.keepHeadAs));
              setReads((n) => n + 1);
            });
          }}
        />
      )}
    </section>
  );
  return <>{renderFolders?.(linked)}{section}</>;
}
