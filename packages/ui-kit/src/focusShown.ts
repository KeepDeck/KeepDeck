/** How a script gives an element the focus: `focusVisible` says whether its
 * ring is drawn. After a press of the mouse WebKit draws none on what a
 * script focuses, whatever moved it there. (Not in TypeScript's DOM yet.) */
export type FocusHow = FocusOptions & { focusVisible?: boolean };

/** A focus a key moved shows where it is. */
export const BY_KEY: FocusHow = { focusVisible: true };

/** A box the app gives the keyboard, for keys to scroll it: a ring round half
 * the window reads as a fault. This asks for none as it is given; at a key
 * pressed in the box WebKit draws one all the same, unless its style has none
 * (`HANDOFF_BOX`). */
export const BY_APP: FocusHow = { preventScroll: true, focusVisible: false };
