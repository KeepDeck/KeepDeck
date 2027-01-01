import { cleanAutoTitle, type Pane, type TitleAgent } from "../domain/deck";

/** Keep the raw title that first supplied this text. Only the terminal
 * tracks every spinner frame. A manual name can be removed at any time,
 * so compare the automatic titles even while the name hides them. */
export function nextAutoTitle(pane: Pane, title: string, agents: readonly TitleAgent[]): string | undefined {
  const glyphs = agents.find((agent) => agent.id === pane.agentType)?.titleGlyphs;
  const text = cleanAutoTitle(title, glyphs);
  // Read the space after a lone decoration before the deck trims it.
  if (text === undefined) return undefined;
  return text === cleanAutoTitle(pane.autoTitle, glyphs) ? pane.autoTitle : title;
}
