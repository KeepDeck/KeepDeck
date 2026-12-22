/** How a script gives an element the focus: `focusVisible` says whether its
 * ring is drawn. After a press of the mouse WebKit draws none on what a
 * script focuses, whatever moved it there. (Not in TypeScript's DOM yet.) */
export type FocusHow = FocusOptions & { focusVisible?: boolean };

/** A focus a key moved shows where it is. */
export const BY_KEY: FocusHow = { focusVisible: true };
