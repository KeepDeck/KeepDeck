import { createContext, type ReactNode } from "react";
import type { TerminalSurface } from "./terminalSurface";

/** The page life's terminal surface, as its views reach it — through
 * useTerminalHole. */
export const TerminalSurfaceContext = createContext<TerminalSurface | null>(null);

/** Hand the page life's one terminal surface to the views under it. */
export function TerminalSurfaceProvider({ surface, children }: { surface: TerminalSurface; children?: ReactNode }) {
  return <TerminalSurfaceContext.Provider value={surface}>{children}</TerminalSurfaceContext.Provider>;
}
