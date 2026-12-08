/**
 * Terminal — pure logic around the xterm/PTY surface: key-event overrides,
 * copy/paste policy, resize-storm coalescing. Everything is testable without
 * xterm or the DOM; environment bindings are injected by the caller. What a
 * pane's terminal writes — a dropped path's framing, whether a key only
 * moved around — is the terminal core's (crates/terminal).
 *
 * Link detection over (wrapped) buffer lines moved to @keepdeck/terminal-kit
 * alongside the xterm link provider that consumes it (`detectLinks`,
 * `logicalLineAt`, `mapRange` and friends now live there).
 */
export * from "./base64";
export * from "./clipboard";
export * from "./keymap";
export * from "./refitPump";
