/**
 * One opaque report a pane's reporter sent through the bridge, as the bridge
 * passes it on — the one shape of every lane that carries its payload
 * verbatim (usage, status, unbindings, companions). Mirrors the Rust
 * `Report` (src-tauri/src/bridge/wire.rs, camelCase).
 */
export interface BridgeReport {
  paneId: string;
  /** PTY verified by the bridge. Absent for older events and file tails. */
  terminalId?: number;
  /** The process that sent it, as its envelope names it — the one reading
   * of the payload's `reporter`, the one the bridge's door checked belongs
   * to the sender's own terminal. Absent when it named none. */
  reporter?: string;
  /** The reporter's own words, opaque here: the agent's normalizers own
   * them. */
  payload: unknown;
}
