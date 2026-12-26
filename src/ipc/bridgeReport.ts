/**
 * One opaque report a pane's reporter sent through the bridge, as the bridge
 * passes it on — the one shape of every lane that carries its payload
 * verbatim (usage, status, unbindings, companions). Mirrors the Rust
 * `Report` (src-tauri/src/bridge/wire.rs, camelCase).
 */
export interface BridgeReport {
  paneId: string;
  /** PTY verified by the bridge; on a file tail's report, the one of the
   * accepted binding the tail was armed from. Absent for older events and for
   * a tail no binding vouched for. */
  terminalId?: number;
  /** The process that sent it, as its envelope names it — the one reading
   * of the payload's `reporter`, the one the bridge's door checked belongs
   * to the sender's own terminal. Absent when it named none. */
  reporter?: string;
  /** The reporter's own words, opaque here: the agent's normalizers own
   * them. */
  payload: unknown;
}
