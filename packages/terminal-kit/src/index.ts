/**
 * @keepdeck/terminal-kit — what the page's terminal surfaces share.
 *
 * What lives here: opening a link the terminal core found under a click
 * (`openLink`, `linkHint`, `resolvePath`, `openErrorHint`), the transient
 * in-pane hint surface (`PaneHintView` + `useTransient`), and the terminals'
 * colours and text size (`TERMINAL_THEME`, `TERMINAL_FONT_SIZE`,
 * `TERMINAL_LINE_HEIGHT`).
 *
 * Its one consumer is the page: a built-in plugin shows a terminal through
 * the host's terminal view, and imports none of this.
 *
 * The link opener imports NO ipc: `TerminalLinkTarget` carries
 * `openUrl`/`openPath`, injected by the page (it binds its Tauri commands;
 * a test hands in `vi.fn()`s), so the kit has no dependency on the page's
 * transport.
 *
 * The views (`PaneHintView`) keep their classNames (`pane-hint`, …), which
 * the page's stylesheet provides.
 */
export {
  linkHint,
  openErrorHint,
  openLink,
  resolvePath,
  type LinkKind,
  type TerminalLinkTarget,
} from "./links";
export { HINT_MS, PaneHintView, type PaneHint } from "./PaneHint";
export { useTransient } from "./useTransient";
export {
  TERMINAL_THEME,
  TERMINAL_FONT_SIZE,
  TERMINAL_LINE_HEIGHT,
  type TerminalPalette,
} from "./theme";
