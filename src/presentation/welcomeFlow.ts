/**
 * The welcome screen opens a blank draft for a new project or a draft seeded
 * by a recent folder. Cancel and Back return to the same recent-folder list.
 * Pure — the hook beside the screen holds one state and applies these.
 */

export interface WelcomeState {
  step: { kind: "choose" } | { kind: "confirm"; dir: string | null };
  /** Every recent folder shown, not only the first few. */
  showAll: boolean;
}

export const WELCOME_AT_START: WelcomeState = { step: { kind: "choose" }, showAll: false };

export type WelcomeAction =
  | { type: "newProject" }
  | { type: "recentFolder"; dir: string }
  | { type: "back" }
  | { type: "showAll" }
  /** A project was made from it: the next welcome starts over. */
  | { type: "reset" };

export function welcomeStep(state: WelcomeState, action: WelcomeAction): WelcomeState {
  switch (action.type) {
    case "newProject":
      return state.step.kind === "choose" ? { ...state, step: { kind: "confirm", dir: null } } : state;
    case "recentFolder":
      return { ...state, step: { kind: "confirm", dir: action.dir } };
    case "back":
      return state.step.kind === "choose" ? state : { ...state, step: { kind: "choose" } };
    case "showAll":
      return state.showAll ? state : { ...state, showAll: true };
    case "reset":
      return WELCOME_AT_START;
  }
}
