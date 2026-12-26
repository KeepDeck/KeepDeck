import type { ViewStateReply, ViewStateRequest } from "./protocol";

/** This closure lives in the logic realm, once per logical view. A new
 * registration or workspace always receives a different port and closure. */
export function retainViewState(port: MessagePort): void {
  let state: string | null = null;
  port.onmessage = ({ data }: MessageEvent<ViewStateRequest>) => {
    if (typeof data === "string") {
      state = data;
    } else if (data.kind === "restore") {
      port.postMessage({ nonce: data.nonce, state } satisfies ViewStateReply);
    } else if (data.kind === "dispose") {
      port.onmessage = null;
      port.close();
    }
  };
}
