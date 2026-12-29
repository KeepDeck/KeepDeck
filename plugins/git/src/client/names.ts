import type { GitName } from "@keepdeck/plugin-api";

export const submoduleNotice = "Submodule contents not checked";
export const headUnavailable = "Git couldn’t read HEAD locally. Check the repository, fetch any missing objects, then click Refresh.";

function escapeText(char: string): string {
  switch (char) {
    case "\\": return "\\\\";
    case "\n": return "\\n";
    case "\r": return "\\r";
    case "\t": return "\\t";
    default: return "\\u" + char.charCodeAt(0).toString(16).padStart(4, "0");
  }
}

/** Display only. Escape literal backslashes too, so a typed "\xff" cannot
 * look like an undecodable byte. Keep slashes and readable ASCII in paths. */
export function gitName(name: GitName): string {
  if (typeof name === "string") {
    return name.replace(/[\\\p{Cc}\p{Bidi_Control}\u2028\u2029]/gu, escapeText);
  }
  return name.bytes.map((byte) => {
    if (byte === 92) return "\\\\";
    if (byte >= 32 && byte < 127) return String.fromCharCode(byte);
    return "\\x" + byte.toString(16).padStart(2, "0");
  }).join("");
}
