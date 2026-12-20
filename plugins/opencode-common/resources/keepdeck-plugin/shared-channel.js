// @ts-check
import { createHash } from "node:crypto";
import { realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { isRecord } from "./guards.js";

/** Each location on one server owns a socket in the generation's private
 * directory. Native's worker cwd is temporary. The regular TUI sometimes
 * omits location at setup, in which case it runs in the project itself.
 * @param {string} [directory]
 * @param {string} [dir] */
export function channelPath(directory, dir = process.env.OPENCODE_KEEPDECK_CHANNEL) {
  if (!dir?.startsWith("/")) return null;
  let project = resolve(directory || ".");
  try {
    project = realpathSync(project);
  } catch {
    // The worktree may have been removed during a plugin reload.
  }
  const key = createHash("sha256").update(project).digest("hex").slice(0, 16);
  return join(dir, key + ".sock");
}

const LIMIT = 8 * 1024 * 1024;
/** @param {import("node:net").Socket} socket @param {unknown} frame */
export function send(socket, frame) {
  const line = JSON.stringify(frame) + "\n";
  if (line.length + socket.writableLength > LIMIT) {
    socket.destroy();
    return;
  }
  socket.write(line);
}

/** @param {import("node:net").Socket} socket
 * @param {(value: Record<string,unknown>)=>void} receive */
export function readFrames(socket, receive) {
  let buffer = "";
  socket.setEncoding("utf8");
  socket.on("error", () => socket.destroy());
  socket.on("data", (chunk) => {
    buffer += chunk;
    if (buffer.length > LIMIT) return socket.destroy();
    for (let i = buffer.indexOf("\n"); i >= 0; i = buffer.indexOf("\n")) {
      try {
        const value = JSON.parse(buffer.slice(0, i));
        buffer = buffer.slice(i + 1);
        if (!isRecord(value)) return socket.destroy();
        receive(value);
      } catch {
        return socket.destroy();
      }
    }
  });
}
