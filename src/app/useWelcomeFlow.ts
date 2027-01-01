import { useCallback, useReducer } from "react";
import { WELCOME_AT_START, welcomeStep, type WelcomeState } from "../presentation/welcomeFlow";

/** The welcome screen's flow, shared by its New project button and ⌘N. */
export interface WelcomeFlow {
  state: WelcomeState;
  startProject(): void;
  /** A recent project clicked: straight to confirming it. */
  choose(dir: string): void;
  back(): void;
  showAll(): void;
  /** A workspace was made: the next time there is none, start over. */
  reset(): void;
}

export function useWelcomeFlow(): WelcomeFlow {
  const [state, dispatch] = useReducer(welcomeStep, WELCOME_AT_START);
  const startProject = useCallback(() => dispatch({ type: "newProject" }), []);
  const choose = useCallback((dir: string) => dispatch({ type: "recentProject", dir }), []);
  const back = useCallback(() => dispatch({ type: "back" }), []);
  const showAll = useCallback(() => dispatch({ type: "showAll" }), []);
  const reset = useCallback(() => dispatch({ type: "reset" }), []);
  return { state, startProject, choose, back, showAll, reset };
}
