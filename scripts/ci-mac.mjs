// The checks only a Mac can do: the code that is macOS's own, linted, and the
// tests that reach it. Linux checks everything else (`native` in ci.yml).
//
// Kept small, and with an impact analysis of its own: a pull request tests
// on the Mac only the crates whose code for macOS it changes. A release
// tests them all, on the Mac that builds it.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isEntryPoint } from "./lib/entry.mjs";
import { gitTestEnv } from "./lib/git-test-env.mjs";

/**
 * Where code for macOS lives, a crate that tests it and its tests, by a part
 * of their names; a home may have several. ciChanges.test.mjs holds this to the sources.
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
  {
    home: "crates/file-preview/impl/", crate: "keepdeck-file-preview",
    tests: ["domain::pdf::", "infrastructure::tests::"],
  },
  {
    home: "crates/keepdeck-git/", crate: "keepdeck-git",
    tests: [
      "conflict::save::", "conflict::resolve::",
      "precomposition_cannot_redirect_a_local_branch_command_to_a_packed_neighbor",
      "only_a_specific_transport_can_reach_the_endpoint",
      "cancellation_during_address_verification_takes_priority_over_local_failures",
      "push_rejects_ambiguous_directory_spelling_and_symbolic_users",
      "filter_foreign_ref_bytes_without_hiding_branch_aliases",
      "local_peer_advertises_exact_names_and_an_empty_result_is_distinct_from_failure",
      "operation::remote::connection::push::tests::publish::",
      "three_blocks_keep_literal_markers_crlf_and_no_final_lf_after_a_manual_save",
      "external_edits_replacements_and_staging_make_the_old_save_stale",
      "neither_leaf_nor_ancestor_links_can_redirect_saves",
      "refuse_binary_oversized_and_cancelled_input_without_exposing_a_partial_document",
      "working_rejects_remaining_markers_even_after_edits",
      "binary_add_mode_and_delete_conflicts_publish_only_the_chosen_path",
      "external_working_edits_require_a_refresh_and_preserve_unrelated_index_data",
      "protected_metadata_and_symlinks_refuse_replacement_but_working_keeps_attributes",
      "gitlink_choice_updates_only_the_index_and_leaves_the_directory_alone",
      "configured_clean_filters_cannot_run_or_resolve_the_path",
      "custom_acl_is_not_removed_by_either_save_or_resolution",
    ],
  },
  // Who is at the other end of a socket, asked by the app's doors, and who
  // started a process, asked by the sessions.
  { home: "crates/keepdeck-pty/", crate: "keepdeck", tests: ["bridge::http::", "unix_door::"] },
  { home: "crates/keepdeck-pty/", crate: "keepdeck-pty-sessions", tests: ["infrastructure::standing::"] },
  {
    home: "src-tauri/", crate: "keepdeck",
    tests: [
      "banners::", "bridge::http::", "dock_window::", "fs_beneath::", "menu::", "plugins_fs_write::", "pointer::", "quit_signal::",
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
  // The shared Git environment reaches every Mac test process.
  if (file === "scripts/lib/git-test-env.mjs") return MAC_CRATES;
  // What every crate is built with.
  if (/^(Cargo\.(toml|lock)|rust-toolchain\.toml|\.cargo\/.*)$/.test(file)) return MAC_CRATES;
  const code = MAC_CODE.filter(({ home }) => file.startsWith(home));
  if (!isMacCode(file, text) && !code.some(({ home }) => file === `${home}Cargo.toml`)) return [];
  return code.length > 0 ? code.map(({ crate }) => crate) : MAC_CRATES;
}

/** @param {readonly string[]} crates @returns {string[][]} the commands of cargo that check them */
export function commandsFor(crates) {
  /** @param {Iterable<string>} names */
  const packages = (names) => [...names].flatMap((crate) => ["-p", crate]);
  const tests = new Set(MAC_CODE.filter(({ crate }) => crates.includes(crate)).flatMap((code) => code.tests));
  return [
    // The app too: its code for macOS calls that of the others, and Linux
    // does not compile it.
    ["clippy", "--locked", "--all-targets", ...packages(new Set([...crates, "keepdeck"])), "--", "-D", "warnings"],
    ["test", "--locked", "--no-fail-fast", ...packages(crates), "--", ...tests],
  ];
}

if (isEntryPoint(import.meta.url)) {
  // Not told which, as in a release or when the analysis failed: all of them.
  const asked = (process.env.MAC_CRATES ?? "").split(" ").filter(Boolean);
  // Tests export the IPC types too; the checkout stays as it was.
  const exports = mkdtempSync(join(tmpdir(), "kd-exports-"));
  const passed = commandsFor(asked.length > 0 ? asked : MAC_CRATES).every((args) => {
    console.log(`cargo ${args.join(" ")}`);
    const env = args[0] === "test" ? gitTestEnv(process.env) : process.env;
    return spawnSync("cargo", args, { stdio: "inherit", env: { ...env, TS_RS_EXPORT_DIR: exports } }).status === 0;
  });
  rmSync(exports, { recursive: true, force: true });
  if (!passed) process.exitCode = 1;
}
