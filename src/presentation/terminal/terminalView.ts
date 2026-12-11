/**
 * A terminal shown where a plugin renders it (a host `TerminalView`): when
 * its hole's input takes the keyboard. No pane holds it, so no pane's focus
 * gives it the keyboard: a press in the view does, and so does the person's
 * input starting to reach the program.
 */

/** Whether a view takes the keyboard as its input goes from `was` to `now`:
 * when it starts to take input — armed, or shown armed — so what the person
 * types goes to the program without a click first. */
export function takesKeyboard(was: boolean, now: boolean): boolean {
  return !was && now;
}
