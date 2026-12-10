/**
 * @keepdeck/terminal-kit — what a terminal surface on the page shares.
 *
 * What lives here: opening a link the terminal core found under a click
 * (`openLink`, `linkHint`, `resolvePath`, `openErrorHint`), the transient
 * in-pane hint surface (`PaneHintView` + `useTransient`), and the terminals'
 * colours and text size (`TERMINAL_THEME`, `TERMINAL_FONT_SIZE`,
 * `TERMINAL_LINE_HEIGHT`).
 *
 * Two deliberate design rules govern this package:
 *
 * 1. **IPC-inverted, transport-agnostic.** The link opener imports NO ipc:
 *    `TerminalLinkTarget` carries `openUrl`/`openPath`, injected by the
 *    consumer (the host binds its Tauri commands; a test hands in
 *    `vi.fn()`s). So the kit has no dependency on the host's transport.
 *
 * 2. **Import-map-agnostic — BUNDLED, not shared.** Unlike @keepdeck/plugin-api
 *    (which the runtime import map resolves to one shared host copy), this kit
 *    is bundled INTO each consumer at build time. Every consumer that depends
 *    on it ships its own copy inside its bundle; there is no runtime dedup and
 *    no import-map entry for it. That is intentional for this stage: the kit is
 *    small pure/UI code, and duplicating it costs far less than the machinery a
 *    shared runtime module would need.
 *
 * A note on styling: the moved views (`PaneHintView`) keep their original
 * classNames (`pane-hint`, …) and lean on the HOST stylesheet to provide them.
 * Built-in plugins ship WITH the app, so host CSS covering their UI is the
 * deliberate builtin-tier rule — a built-in surface is host chrome by another
 * name. An external-tier consumer would ship its own styles instead.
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
