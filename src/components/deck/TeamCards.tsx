/**
 * The teams level of the stage: one card per team, gridded.
 *
 * What a card SAYS is `teamCardView`'s (presentation/teamCardView.ts); this
 * file draws it and turns each described action into the callback it owns.
 * The card is seven things — dot, name, ⋯ menu, branch, how many agents,
 * the directory, the tasks line — and nothing else: no agent statuses, no
 * terminal, no error text, no buttons. Retry lives in the menu like
 * everything else a card can do. One anatomy for every state; a team of
 * one is drawn like any other.
 *
 * The projection is recomputed on every render: besides the deck and the
 * heads it reads where each agent stands (`markOf`) and whom each team's
 * Suspend and Resume would take (`actsOf`) — the orchestrator's live
 * answers, which move with the agents' processes, the sweep's folder verdict
 * and the agent catalog, none of them a prop here. It is a handful of
 * teams. The task board is a local store read where it is used, like the
 * usage chips'.
 */
import { useRuntimePart } from "../../app/runtimeContext";
import { useHeldBoard } from "../../app/tasks/useHeldBoard";
import type { GitPosition, TeamActs, Workspace } from "../../domain/deck";
import type { Snapshot } from "../../ipc/generated/arrangement/Snapshot";
import type { MarkOf } from "../../presentation/agentMark";
import type { ShapeAsk } from "../../presentation/stage/afterShape";
import { TEAM_CARD_WORDS, teamCardsViewOn, type TeamCardView } from "../../presentation/teamCardView";
import { TEAM_MENU_WORDS, teamShapeOf } from "../../presentation/teamMenuView";
import { BranchBadge } from "../../ui/badges";
import { ChevronDownIcon } from "@keepdeck/ui-kit/icons";
import { RenameInput } from "../../ui/RenameInput";
import { MenuButton } from "../../ui/MenuButton";
import { useInlineRename, type InlineRename } from "../../ui/useInlineRename";
import { useSingleClick } from "../../ui/useSingleClick";
import { teamMenuActions } from "./teamMenuActions";

export interface TeamCardsProps {
  workspace: Workspace;
  /** What each agent's dot shows, the same the strip reads. */
  markOf: MarkOf;
  /** Live git heads by directory — a card's branch follows the head. */
  gitHeads: ReadonlyMap<string, GitPosition>;
  /** Whom each team's Suspend and Resume would take right now. */
  actsOf(teamId: string): TeamActs | null;
  /** The arrangement's last snapshot — each team's shape, which its menu
   * offers the shape's lines by — or null before the first. */
  arrangement: Snapshot | null;
  /** Whether this layer may hold the keyboard; a rename in flight is
   * dropped the moment it may not (a dialog over it, another workspace). */
  keyboardFocusEnabled: boolean;
  /** Drill into the team. */
  onEnter(teamId: string): void;
  /** Open the team's board — its line's act. */
  onOpenBoard(teamId: string): void;
  onAddMember(teamId: string): void;
  onRename(teamId: string, name: string): void;
  /** Choose where the team's next sessions start. */
  onChangeDirectory(teamId: string): void;
  onDisband(teamId: string): void;
  /** Re-issue the failed worktree create behind a card. */
  onRetry(teamId: string): void;
  /** Ask the team's stopped agents back — no question asked. */
  onResume(teamId: string): void;
  /** Ask to stop the team's running agents — its confirm decides. */
  onSuspend(teamId: string): void;
  /** Ask the team's arrangement what a line of its shape asks. */
  onShapeTeam(teamId: string, ask: ShapeAsk): void;
  /** A rename started on a card, from its menu or its name. */
  onRenameStart(): void;
}

export function TeamCards({
  workspace,
  markOf,
  gitHeads,
  actsOf,
  arrangement,
  keyboardFocusEnabled,
  onEnter,
  onOpenBoard,
  onAddMember,
  onRename,
  onChangeDirectory,
  onDisband,
  onRetry,
  onResume,
  onSuspend,
  onShapeTeam,
  onRenameStart,
}: TeamCardsProps) {
  const tasks = useRuntimePart("tasks");
  const board = useHeldBoard(tasks.feed, workspace.id);
  const cards = teamCardsViewOn(
    workspace,
    markOf,
    gitHeads,
    board,
    actsOf,
    (teamId) => teamShapeOf(arrangement, teamId),
  );
  // One rename behaviour for every surface that has one ([F11]); an empty
  // commit is "back to the auto name", which renameTeam implements.
  const inline = useInlineRename((teamId, name) => onRename(teamId, name), keyboardFocusEnabled);
  const rename: InlineRename = {
    ...inline,
    start(teamId, current) {
      onRenameStart();
      inline.start(teamId, current);
    },
  };
  return (
    <div className="deck__teams" role="list" aria-label="Teams">
      {cards.map((card) => (
        <TeamCard
          key={card.id}
          card={card}
          rename={rename}
          live={keyboardFocusEnabled && inline.editing === null}
          onEnter={onEnter}
          onOpenBoard={onOpenBoard}
          onAddMember={onAddMember}
          onChangeDirectory={onChangeDirectory}
          onDisband={onDisband}
          onRetry={onRetry}
          onResume={onResume}
          onSuspend={onSuspend}
          onShape={onShapeTeam}
        />
      ))}
    </div>
  );
}

function TeamCard({
  card,
  rename,
  live,
  onEnter,
  onOpenBoard,
  onAddMember,
  onChangeDirectory,
  onDisband,
  onRetry,
  onResume,
  onSuspend,
  onShape,
}: {
  card: TeamCardView;
  rename: InlineRename;
  /** The layer may hold the keyboard and no rename is under way: a click on
   * the name may open the team. */
  live: boolean;
  onEnter(teamId: string): void;
  onOpenBoard(teamId: string): void;
  onAddMember(teamId: string): void;
  onChangeDirectory(teamId: string): void;
  onDisband(teamId: string): void;
  onRetry(teamId: string): void;
  onResume(teamId: string): void;
  onSuspend(teamId: string): void;
  onShape(teamId: string, ask: ShapeAsk): void;
}) {
  const actions = teamMenuActions(card.menu, {
    addMember: () => onAddMember(card.id),
    rename: () => rename.start(card.id, card.name),
    changeDirectory: () => onChangeDirectory(card.id),
    resume: () => onResume(card.id),
    suspend: () => onSuspend(card.id),
    disband: () => onDisband(card.id),
    retry: () => onRetry(card.id),
    shape: (ask) => onShape(card.id, ask),
  });
  const editing = rename.editing === card.id;
  // The name opens on a click that stood alone: a double click on it is a
  // rename, and the team it would open covers the card it renames. One still
  // waiting opens nothing once a rename begins or the layer goes.
  const openByName = useSingleClick(() => onEnter(card.id), live);
  return (
    <article
      className={card.className}
      data-team-id={card.id}
      role="listitem"
      aria-label={TEAM_CARD_WORDS.card(card.name)}
      // The whole card is the way in; the menu, the directory and the tasks line
      // below stop their own clicks.
      onClick={() => onEnter(card.id)}
    >
      <div className="team-card__head">
        <span
          className={`team-card__dot team-dot team-dot--${card.dot}`}
          role="img"
          aria-label={TEAM_CARD_WORDS.dot[card.dot]}
          title={TEAM_CARD_WORDS.dot[card.dot]}
        />
        {editing ? (
          <RenameInput
            rename={rename}
            className="team-card__rename"
            label={TEAM_MENU_WORDS.renameField}
            contained
          />
        ) : (
          <button
            type="button"
            className="team-card__open"
            title={TEAM_CARD_WORDS.openHint}
            onClick={(event) => {
              event.stopPropagation();
              openByName(event);
            }}
            onDoubleClick={(event) => {
              event.stopPropagation();
              rename.start(card.id, card.name);
            }}
          >
            <span className="team-card__name">{card.name}</span>
          </button>
        )}
        <span className="team-card__menu" onClick={(event) => event.stopPropagation()}>
          <MenuButton
            variant="ghost"
            size="sm"
            actions={actions}
            ariaLabel={TEAM_MENU_WORDS.ariaLabel(card.name)}
          />
        </span>
      </div>
      <div className="team-card__meta">
        {card.branch !== null && (
          <BranchBadge
            className="team-card__branch"
            size="sm"
            label={card.branch}
            title={card.branch}
          />
        )}
        <span className="team-card__count">{TEAM_CARD_WORDS.agents(card.size)}</span>
      </div>
      {card.dirOpens ? (
        <button
          type="button"
          className="team-card__dir team-card__dir--door"
          title={TEAM_CARD_WORDS.changeDirectoryHint(card.cwd)}
          aria-label={TEAM_CARD_WORDS.changeDirectory(card.name)}
          onClick={(event) => {
            event.stopPropagation();
            onChangeDirectory(card.id);
          }}
        >
          <span className="team-card__dir-name">{card.dir}</span>
          <ChevronDownIcon />
        </button>
      ) : (
        <span className="team-card__dir" title={card.cwd}>
          {card.dir}
        </span>
      )}
      {card.tasksLine !== null && (
        <button
          type="button"
          className="team-card__tasks team-card__tasks--door kd-one-line"
          title={TEAM_CARD_WORDS.board(card.name)}
          onClick={(event) => {
            // Its own act: the card under it would open the team.
            event.stopPropagation();
            onOpenBoard(card.id);
          }}
        >
          {card.tasksLine}
        </button>
      )}
    </article>
  );
}
