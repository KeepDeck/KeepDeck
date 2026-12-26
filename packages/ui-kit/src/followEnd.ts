/**
 * `VirtualList`'s `followEnd` as rules with no React in them: where the
 * view stands, and whether a change of the rows is followed to the foot.
 * The hook reads the scroll and applies what these answer.
 */

/** How near the foot the view counts as "at the end" — a pixel's
 * rounding, not a band the person must aim for. */
export const END_SLACK_PX = 2;

/** Whether the view stands at the list's foot. */
export function atListFoot(box: { scrollTop: number; clientHeight: number; scrollHeight: number }): boolean {
  return box.scrollTop + box.clientHeight >= box.scrollHeight - END_SLACK_PX;
}

/**
 * Whether a commit follows the rows to the foot: the list follows, its
 * rows changed, the view stood at the foot just before — and the change
 * is not the person's own (a fold they opened stays where its hold puts
 * it, and the hold is the fold's to keep). A list that fits its box stands
 * at its start as much as at its foot (`atStart`): it follows a row that
 * came or went, not the same rows drawn anew in a box grown smaller.
 */
export function followsChange(input: { on: boolean; changed: boolean; sameRows: boolean; atStart: boolean; wasAtFoot: boolean; eased: boolean }): boolean {
  return input.on && input.changed && input.wasAtFoot && !input.eased && !(input.atStart && input.sameRows);
}

/**
 * Whether the view is held at the foot by intent, after a commit: a
 * follow holds it there — rows guessed short are still being measured
 * toward the foot, and the geometry says "not at the foot" until they
 * are; the person's own fold lets go of it (they are reading what it
 * opened). Otherwise as it was.
 */
export function pinAfterCommit(input: { pinned: boolean; followed: boolean; eased: boolean }): boolean {
  if (input.followed) return true;
  return input.eased ? false : input.pinned;
}

/**
 * After a scroll: the person scrolling up lets go of the foot; the list's
 * own corrections toward it never move up. Up is counted from the lowest
 * the view has stood since it was held (`peak`), never from the last
 * event: a slow scroll moves a pixel an event, and no one step of it is
 * past the slack (reviewer-2, task-295).
 */
export function pinAfterScroll(input: { pinned: boolean; scrollTop: number; peak: number }): { pinned: boolean; peak: number } {
  if (!input.pinned) return { pinned: false, peak: input.scrollTop };
  const peak = Math.max(input.peak, input.scrollTop);
  return { pinned: input.scrollTop >= peak - END_SLACK_PX, peak };
}

/**
 * What a list that stops following keeps of its hold: nothing. While off
 * it hears no scroll, so a hold kept through it would outlive whatever
 * the person did meanwhile — and pull them back to an old foot when it
 * follows again (reviewer-3, task-294).
 */
export function holdWhileOff(input: { on: boolean; pinned: boolean; atFoot: boolean }): { pinned: boolean; atFoot: boolean } {
  return input.on ? { pinned: input.pinned, atFoot: input.atFoot } : { pinned: false, atFoot: false };
}

/** Where the view counts as standing for the next change: held at the
 * foot, or at it as read now. */
export function footAfter(input: { pinned: boolean; readAtFoot: boolean }): boolean {
  return input.pinned || input.readAtFoot;
}
