/**
 * Deck — the core model: workspaces owning agent panes, a team's cap, the
 * deck reducer, hit-test geometry for drag-reordering the workspace strip,
 * close-hotkey policy, and the deck document's schema + tolerant codec
 * (persist).
 */
export * from "./attention";
export * from "./hotkeys";
export * from "./layout";
export * from "./placementRefusals";
export * from "./paneBody";
export * from "./panes";
export * from "./paneVisibility";
export * from "./persist";
export * from "./stripDnd";
export * from "./reducer";
export * from "./agentLifecycle";
export * from "./spotlights";
export * from "./stage";
export * from "./teams";
export * from "./workspaces";
export * from "./roots";
