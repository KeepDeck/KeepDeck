import type { ShapeAsk } from "./stage/afterShape";
import type { TeamMenuItem } from "./teamMenuView";
import type { LayoutMark } from "./workspaceCrumbView";

/**
 * What the deck bar says about the stage's level, decided apart from the
 * bar: the level itself (the view the controller composes and the bar
 * draws) and every word its level controls speak.
 */

/**
 * Where the stage is, as the bar says it. At the teams level the one door is
 * a new team (null while none can be started). Inside a team: what the team
 * is and where it works, and the door to another member, with the refusal's
 * words when the team is full. The way back up is the workspace crumb's.
 */
export type BarLevel =
  | { kind: "teams"; onAddTeam: (() => void) | null }
  | {
      kind: "team";
      /** Which team — a rename left open on one must not survive a switch. */
      teamId: string;
      name: string;
      /** The mark beside the name while the person's own layout stands
       * (`layoutMark`); null for the even grid. */
      mark: LayoutMark | null;
      branch: string | null;
      canAddMember: boolean;
      /** The add control's tooltip, which is also where a refusal is explained. */
      addMemberTitle: string;
      onAddMember(): void;
      /** The crumb's ⋯ — the team's one line-set (`teamMenuView`). */
      menu: readonly TeamMenuItem[];
      onRename(name: string): void;
      onChangeDirectory(): void;
      onResume(): void;
      onSuspend(): void;
      onDisband(): void;
      onRetry(): void;
      /** Ask the team's arrangement what a line of its shape asks. */
      onShape(ask: ShapeAsk): void;
    };

/** The bar's words for its level controls. */
export const BAR_WORDS = {
  addTeam: "+ Team",
  addTeamLabel: "Start a team",
  addTeamTip: "Start a team — with its directory",
  addMember: "+ Member",
  addMemberLabel: "Add a member",
  /** The alert's title when ⌘T asks for a member the door refuses. */
  addMemberRefused: "Can't add a member",
} as const;
