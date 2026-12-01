#!/usr/bin/env bash
# Regenerate the task store's generated code — the one place that says how:
#   - crates/tasks/impl/src/infrastructure/store/schema.rs, from the SQL
#     migrations
#     (`diesel print-schema`; Diesel checks every query against it);
#   - src/ipc/generated/tasks/*.ts, the TS side of the store's wire types
#     (ts-rs, run by the crate's export tests), the board's real lives
#     the page's feed is tested on (feedExamples.ts) and the status ladder
#     (ladder.ts), each written by its test;
#   - src/ipc/generated/shell/*.ts and src/ipc/generated/artifacts/*.ts,
#     the TS side of the answers the app shell's own doors give (ts-rs, run
#     by the app crate's export tests) — the root claim's refusal, which the
#     task board's toggle words too, and the artifacts' toggle;
#   - src/ipc/generated/roles/*.ts, the role catalog's wire (ts-rs, run by
#     the roles crate's export tests), the shipped catalog the page's tests
#     read (catalogExamples.ts), the seats its own reading of one is
#     held to (seatExamples.ts), and the addresses its one spelling of a
#     pseudonym's is held to (addressExamples.ts). Cleared first, so a type renamed or
#     removed leaves no file behind; kept as ts-rs writes them, as a plain
#     test run writes them too (.gitattributes).
# All are committed. CI runs this and fails when the tree changes.
# Needs diesel_cli 2.3.13 (CI pins it):
#   cargo install diesel_cli --version '=2.3.13' --no-default-features --features sqlite-bundled --locked
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
# diesel formats schema.rs through rustfmt and, when it cannot run it, writes
# the schema unformatted without a word — a diff that reads as drift. Asked
# from the crate, so it is the rustfmt of the toolchain diesel will get.
if ! (cd "$root/crates/tasks/impl" && rustfmt --version) >/dev/null 2>&1; then
  echo "error: rustfmt does not run here, and diesel print-schema would write schema.rs unformatted — add rustfmt to the toolchain (rust-toolchain.toml lists it)" >&2
  exit 1
fi
db="$(mktemp -d)/schema.db"
(
  cd "$root/crates/tasks/impl"
  diesel migration run --database-url "$db" >/dev/null
  diesel print-schema --database-url "$db" > src/infrastructure/store/schema.rs
)
generated="$root/src/ipc/generated"
rm -rf "$generated/tasks" "$generated/shell" "$generated/artifacts" "$generated/roles"
(cd "$root" && cargo test -q -p keepdeck-tasks --lib -- export_bindings the_feed_s_examples_are_written_beside_the_exported_types the_ladder_is_written_beside_the_exported_types >/dev/null)
(cd "$root" && cargo test -q -p keepdeck --lib -- export_bindings >/dev/null)
(cd "$root" && cargo test -q -p keepdeck-roles --lib -- export_bindings the_shipped_catalog_is_written_beside_the_exported_types the_seat_examples_are_written_beside_the_exported_types the_address_examples_are_written_beside_the_exported_types the_page_s_patience_is_written_beside_the_exported_types the_mail_address_examples_are_written_beside_the_exported_types >/dev/null)
written=("$generated/tasks/"*.ts "$generated/shell/"*.ts "$generated/artifacts/"*.ts)
# ts-rs leaves a space at the end of some lines; the repo's diff check
# refuses trailing whitespace, so the generated files are trimmed.
perl -pi -e 's/[ \t]+$//' "${written[@]}"
# Every integer crosses IPC as a JS number: an i64 left without
# #[ts(type = "number")] would generate `bigint` and lie about the wire.
if grep -l "bigint" "${written[@]}" "$generated/roles/"*.ts; then
  echo "error: a generated type says bigint — mark the field #[ts(type = \"number\")]" >&2
  exit 1
fi
