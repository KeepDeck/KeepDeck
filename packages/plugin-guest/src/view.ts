import { isJsonRecord, isJsonValue, type Disposable, type JsonValue, type ViewFacts } from "@keepdeck/plugin-api";
import { PLUGIN_WIRE_VERSION, type ViewDelivery, type ViewReady } from "./protocol";

function readState(raw: string | null): JsonValue {
  if (raw === null) return null;
  try {
    const value: unknown = JSON.parse(raw);
    return isJsonValue(value) ? value : null;
  } catch {
    return null;
  }
}

export interface PluginView {
  /** Called once on connection. The state belongs to this view in this
   * workspace lifetime. Save a snapshot whenever working state changes. */
  init(facts: ViewFacts, state: JsonValue, save: (snapshot: JsonValue) => void): void;
  update(facts: ViewFacts): void;
}

/** Call from the declared <view-id>.html document, before its load event.
 * The view has no connection to the privileged PluginContext. */
export function bootstrapPluginView(view: PluginView): Disposable {
  let current: MessagePort | undefined;
  function connect(event: MessageEvent<unknown>) {
    const data = event.data;
    if (event.source !== window.parent || !isJsonRecord(data) || data.kind !== "kd-view" ||
        data.apiVersion !== PLUGIN_WIRE_VERSION || typeof data.nonce !== "string") return;

    current?.close();
    const { port1, port2 } = new MessageChannel();
    current = port1;
    port1.onmessage = ({ data: message }: MessageEvent<ViewDelivery>) => {
      if (current !== port1) return;
      if (message.kind === "init") {
        view.init(message.facts, readState(message.state), (value) => port1.postMessage(JSON.stringify(value)));
      } else if (message.kind === "update") {
        view.update(message.facts);
      }
    };
    window.parent.postMessage({
      kind: "kd-view", apiVersion: PLUGIN_WIRE_VERSION, nonce: data.nonce, url: window.location.href,
    } satisfies ViewReady, event.origin, [port2]);
  }
  window.addEventListener("message", connect);
  return {
    dispose() {
      window.removeEventListener("message", connect);
      current?.close();
      current = undefined;
    },
  };
}
