import { isJsonRecord, type ViewFacts, type ViewInstance, type VisibleView } from "@keepdeck/plugin-api";
import { PLUGIN_WIRE_VERSION, type ViewChallenge, type ViewDelivery, type ViewStateRequest } from "./rpc/protocol";
import { originOf } from "./url";

/** One instance port to the logic realm. Only the current document can
 * exchange facts and state, never RPC. Port identity scopes all writes to
 * this registration and workspace, even across a reload of the same URL. */
export function createExternalView(
  url: string,
  label: string,
  initial: VisibleView,
  logic: MessagePort,
): ViewInstance {
  const origin = originOf(url);
  const { id, instance } = initial.workspace;
  let facts: ViewFacts = initial;
  let disposed = false;
  let mounted: HTMLIFrameElement | null = null;
  let disconnect: (() => void) | undefined;
  let connected: MessagePort | undefined;

  function load(frame: HTMLIFrameElement) {
    if (disposed || mounted !== frame) return;
    disconnect?.();
    const parent = frame.ownerDocument.defaultView;
    const source = frame.contentWindow;
    if (!parent || !source) return;

    // WindowProxy survives navigation. A challenge addressed to the exact
    // origin and a port supplied by the answering document bind this load.
    const nonce = crypto.getRandomValues(new Uint32Array(4)).join("-");
    let port: MessagePort | undefined;
    function receive(event: MessageEvent<unknown>) {
      const data = event.data;
      if (event.source !== source || event.origin !== origin || !isJsonRecord(data) ||
          data.kind !== "kd-view" || data.apiVersion !== PLUGIN_WIRE_VERSION || data.nonce !== nonce ||
          typeof data.url !== "string" || data.url.split("#", 1)[0] !== url ||
          !event.ports[0] || frame.contentWindow !== source) return;
      parent?.removeEventListener("message", receive);
      const documentPort = event.ports[0];
      port = documentPort;
      logic.onmessage = ({ data: reply }: MessageEvent<unknown>) => {
        if (port !== documentPort || !isJsonRecord(reply) || reply.nonce !== nonce ||
            !(typeof reply.state === "string" || reply.state === null)) return;
        logic.onmessage = null;
        connected = documentPort;
        documentPort.onmessage = ({ data: state }: MessageEvent<unknown>) => {
          if (connected === documentPort && typeof state === "string") logic.postMessage(state);
        };
        documentPort.postMessage({ kind: "init", facts, state: reply.state } satisfies ViewDelivery);
      };
      logic.postMessage({ kind: "restore", nonce } satisfies ViewStateRequest);
    }
    disconnect = () => {
      parent.removeEventListener("message", receive);
      logic.onmessage = null;
      connected = undefined;
      if (port) {
        port.onmessage = null;
        port.close();
      }
      port = undefined;
      disconnect = undefined;
    };
    parent.addEventListener("message", receive);
    source.postMessage({ kind: "kd-view", apiVersion: PLUGIN_WIRE_VERSION, nonce } satisfies ViewChallenge, origin);
  }

  function attach(frame: HTMLIFrameElement | null) {
    disconnect?.();
    mounted = frame;
  }

  return {
    Component: () => (
      <iframe
        ref={attach}
        onLoad={(event) => load(event.currentTarget)}
        className="dock__plugin-frame"
        title={label}
        sandbox="allow-scripts allow-same-origin"
        src={url}
      />
    ),
    update(next) {
      if (disposed) return;
      if (next.place !== "hidden" && (next.workspace.instance !== instance || next.workspace.id !== id)) return;
      facts = next;
      connected?.postMessage({ kind: "update", facts } satisfies ViewDelivery);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      disconnect?.();
      mounted = null;
      logic.postMessage({ kind: "dispose" } satisfies ViewStateRequest);
      logic.close();
    },
  };
}
