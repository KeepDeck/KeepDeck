// The checks only a Mac can do: the code that is macOS's own, linted, and the
// tests that reach it. Linux checks everything else (`native` in ci.yml).
//
// Kept small, and with an impact analysis of its own: a pull request builds
// on the Mac only the crates whose code for macOS it changes. A release
// checks them all, on the Mac that builds it.
import { spawnSync } from "node:child_process";
import { isEntryPoint } from "./lib/entry.mjs";

/**
 * Where code for macOS lives, the crate that tests it and its tests, by a
 * part of their names. ciChanges.test.mjs holds this to the sources.
 * @type {readonly { home: string, crate: string, tests: readonly string[] }[]}
 */
export const MAC_CODE = [
  {
    home: "crates/terminal/impl/", crate: "keepdeck-terminal",
    tests: ["infrastructure::macos::", "infrastructure::paint::", "infrastructure::render_loop::"],
  },
  { home: "crates/banners/impl/", crate: "keepdeck-banners", tests: ["infrastructure::"] },
  {
    home: "crates/window/impl/", crate: "keepdeck-window",
    tests: [
      "a_change_within_2_s_of_a_display_change_is_not_kept_and_the_next_one_is",
      "a_window_s_frame_dropped_hears_the_displays_no_more_and_its_machine_ends",
    ],
  },
  // Who is at the other end of a socket, asked by the app's doors.
  { home: "crates/keepdeck-pty/", crate: "keepdeck", tests: ["bridge::http::", "unix_door::"] },
  {
    home: "src-tauri/", crate: "keepdeck",
    tests: [
      "banners::", "bridge::http::", "fs_beneath::", "menu::", "plugins_fs_write::", "pointer::", "quit_signal::",
      "single::", "terminal_core::", "unix_door::", "voice::permission::", "window_frame::",
    ],
  },
];

/** Every crate with such tests, once. */
export const MAC_CRATES = [...new Set(MAC_CODE.map(({ crate }) => crate))];

/**
 * Whether a file is code for macOS, by its path or by its own words.
 * @param {string} file
 * @param {string} text what it holds, empty when the request removes it
 */
export function isMacCode(file, text) {
  // It names the platform's crates only to refuse them to a domain.
  if (!file.endsWith(".rs") || file.startsWith("crates/keepdeck-purity/")) return false;
  return /\/macos(\/|\.rs$)|^crates\/banners\/impl\/src\/infrastructure\/|^crates\/terminal\/impl\/src\/infrastructure\/(paint|render_loop)/.test(file)
    || /target_os = "macos"|target_vendor = "apple"|\bobjc2/.test(text);
}

/**
 * The crates to check on a Mac for a changed file.
 * @param {string} file
 * @param {string} text what it holds, empty when the request removes it
 * @returns {readonly string[]}
 */
export function macCratesOf(file, text) {
  // What every crate is built with.
  if (/^(Cargo\.(toml|lock)|rust-toolchain\.toml|\.cargo\/.*)$/.test(file)) return MAC_CRATES;
  const code = MAC_CODE.find(({ home }) => file.startsWith(home));
  if (code && file === `${code.home}Cargo.toml`) return [code.crate];
  if (!isMacCode(file, text)) return [];
  return code ? [code.crate] : MAC_CRATES;
}

/** @param {readonly string[]} crates @returns {string[][]} the commands of cargo that check them */
export function commandsFor(crates) {
  const packages = crates.flatMap((crate) => ["-p", crate]);
  const tests = new Set(MAC_CODE.filter(({ crate }) => crates.includes(crate)).flatMap((code) => code.tests));
  return [
    ["clippy", "--locked", "--all-targets", ...packages, "--", "-D", "warnings"],
    ["test", "--locked", "--no-fail-fast", ...packages, "--", ...tests],
  ];
}

if (isEntryPoint(import.meta.url)) {
  // Not told which, as in a release or when the analysis failed: all of them.
  const asked = (process.env.MAC_CRATES ?? "").split(" ").filter(Boolean);
  for (const args of commandsFor(asked.length > 0 ? asked : MAC_CRATES)) {
    console.log(`cargo ${args.join(" ")}`);
    if (spawnSync("cargo", args, { stdio: "inherit" }).status !== 0) process.exit(1);
  }
}
