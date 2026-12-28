import { INTERNAL_ERROR, errorReply, readMcpReply, type McpCaller, type McpReply } from "../../domain/mcp";
import { log } from "../../ipc/log";
import { onMcpRequest, respondMcp, type McpRequest } from "../../ipc/mcpBridge";

/** Answers one request line with at most one reply line — the projection
 * layer. `null` means "no reply": notifications must never be answered, and
 * the Rust side parked nothing for them. */
export type McpLineHandler = (
  line: string,
  caller: McpCaller,
) => Promise<McpReply> | McpReply;

/** The transport legs the pump sits between — injectable for tests. */
export interface McpPumpPorts {
  subscribe(handler: (request: McpRequest) => void): Promise<() => void>;
  respond(id: number, reply: string): Promise<void>;
}

export interface McpRequestPump {
  /** Resolves once the event subscription has settled: `true` when it
   * REGISTERED on the backend, `false` when it failed — never rejects.
   * Until it resolves, requests the socket forwards reach nobody; and a
   * `false` means they never will, so the caller must not bring a socket
   * up behind this pump. */
  ready: Promise<boolean>;
  dispose(): void;
}

/**
 * Answer EVERY socket request with exactly one reply. A handler that throws
 * still answers (JSON-RPC internal error, request id echoed): silence would
 * cost the client the bridge's full 30s timeout per request, and the parked
 * connection thread with it. A reply that fails to deliver is logged — the
 * Rust side has already abandoned or will time the slot out, so there is
 * nothing better to do from here.
 */
export function createMcpRequestPump(
  handleLine: McpLineHandler,
  ports: McpPumpPorts = { subscribe: onMcpRequest, respond: respondMcp },
): McpRequestPump {
  let disposed = false;
  let unlisten: (() => void) | null = null;

  async function release(unsubscribe: () => void) {
    try {
      await unsubscribe();
    } catch {
      log.warn("web:mcp", "request subscription cleanup failed");
    }
  }

  const ready = ports
    .subscribe(({ id, line, pane, session, viaService }) => {
      if (disposed) return;
      void (async () => {
        let reply: string | null;
        try {
          // No await between the final access check and handing the bytes to the bridge.
          reply = readMcpReply(await handleLine(line, { pane, session, viaService }));
        } catch {
          reply = errorReply(line, INTERNAL_ERROR, "The request could not be processed.");
        }
        if (reply === null) {
          // Only the TRANSPORT knows whether a slot is parked for this
          // line — id 0 is its "no reply expected" sentinel. The projection
          // declining any other id (the two sides can disagree on what
          // counts as a notification — parsers differ) must still answer,
          // or the client pays the bridge's full timeout for silence.
          if (id === 0) return;
          reply = errorReply(
            line,
            INTERNAL_ERROR,
            "the deck produced no reply for this request",
          );
        }
        try {
          await ports.respond(id, reply);
        } catch {
          log.warn(
            "web:mcp",
            `reply ${id} failed to deliver`,
          );
        }
      })();
    })
    .then((un) => {
      // Disposed while the subscription was still settling: release it now,
      // or the dead pump would keep consuming events forever.
      if (disposed) void release(un);
      else unlisten = un;
      return true;
    })
    .catch(() => {
      // No subscription means no inbound requests, EVER. Reported, not
      // thrown — and reported as `false`, because the caller's decision
      // (whether to serve at all) depends on it.
      log.warn("web:mcp", "request subscription failed");
      return false;
    });

  return {
    ready,
    dispose() {
      disposed = true;
      if (unlisten) void release(unlisten);
      unlisten = null;
    },
  };
}
