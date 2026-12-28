# Highlighting benchmark

Run from a KeepDeck checkout containing commit `1b260f05029fb7004aff01717aceb4831d6221c6`.
The two real inputs come from Git objects, so the working tree can differ. This
standalone directory has its own npm lock and Cargo workspace. It needs no
application build, login, server or pnpm install. Use a disposable checkout
for the generated dependencies and results. Run each command separately.

## Reproduce

Tested with Node 24.12.0, npm 11.7.0, Rust/Cargo 1.100.1, a C compiler and
Xcode on macOS 15.7.4 arm64. The WebKit run requires a macOS GUI session.
The Node and native runs work independently of Swift.

```sh
cd benchmarks/highlight
git cat-file -e '1b260f05029fb7004aff01717aceb4831d6221c6^{commit}'
npm ci --ignore-scripts --no-audit --no-fund
node run.mjs node

cargo build --manifest-path native/Cargo.toml --release --locked -j 2
node run.mjs native

mkdir -p out/home
swiftc webkit.swift -o out/webkit
HOME="$PWD/out/home" ./out/webkit </dev/null
node run.mjs webkit
```

The probe prints the system WKWebView user agent and available APIs. The
runner uses an offscreen, nonpersistent web view and a local Blob worker.
Each engine/input gets a fresh process. Results go to `out/<runtime>.json`
after each input, with run metadata, SHA-256, UTF-16 lengths and offsets,
per-pass timings, payload bytes, one style probe, and any failures. A failed
case sets a nonzero exit status after the remaining cases run. A missing
grammar is recorded separately. Each subprocess has a 60-second guard.

Optional arguments select an engine, fixture and repeat count. Leave a
filter empty to run all. Filtered reports have the filters in their names.

```sh
node run.mjs webkit lezer json1000 5
node run.mjs node '' tsx 5
node run.mjs native tree-sitter rust 5
```

## Inputs and output

- `ts` repeats a numbered declaration 3,000 times with LF and no final LF.
  `tsx` is VirtualList.tsx and `rust` is the tasks create.rs from the pinned revision.
- `jsx`, `unfinished` and `mixed` exercise JSX comments, incomplete multiline
  input and fenced Markdown with TS, JSON and Rust. They include CRLF,
  non-ASCII text and a supplementary character.
- `flat` holds 4,000 zeros. `json500`, `json1000` and `json2000` nest arrays
  as `[previous,0]`. Only flat and depth 2,000 have the same length of 8,001.
- Every run covers the whole document. Output consists of unsigned 32-bit
  triples `[start, end, style]` in UTF-16 code units, end exclusive, zero
  for gaps. JS checks ordering, limits and surrogate boundaries. Token-tree
  adapters check their text against the source. Native code advances from
  contiguous UTF-8 byte slices and checks the full UTF-16 length. Style IDs
  are local. Boundaries, palette, token counts and fidelity vary. A probe
  or a parser error count alone cannot establish visual correctness.

## Reading the numbers

All timings are milliseconds. Cold adds JS bundle load (including worker
startup in WebKit), engine initialization and first full output. Process
startup, input transfer and fixture preparation are excluded. Native cold
starts at grammar configuration. Five warm full passes precede five edits
alternating a single code unit and its original value. Lezer reuses tree
fragments for edits only. Every edit emits full-document ranges, including
unchanged regions. The console reports medians of total work per pass.

- `parse` ends at the engine's first usable output. For Lezer this is a
  syntax tree, for Tree-sitter the collected highlight events, and for
  Shiki, Prism and Highlight.js the styled tokens. Highlight.js also builds
  HTML internally. The adapter reads the pinned version's private emitter.
- `pack` covers conversion to triples, including Lezer's highlightTree
  traversal. Compare `total` across engines. Lezer error diagnostics and
  DOM text checks run outside these two timers.
- In WebKit `roundTrip` times transferring the range buffer to the page
  and receiving a short acknowledgement sent before rendering. `dom`
  builds spans for up to 40 lines from the start, using a synthetic palette,
  and forces layout. A single long line can involve the entire payload.
  The timer rounds to about 1 ms. Zero can mean below resolution.
  Display presentation, React, native IPC and actual scrolling are outside
  this experiment.
- `rss` is the peak MiB of a fresh Node or native process including runtime,
  input and repeated passes. WebContent memory is unavailable here. Payload
  size excludes style definitions. The CLI's own RSS would omit the worker.

## Coverage limits

Shiki uses One Dark Pro and five grammars with Oniguruma WASM (`onig`) or
JS regex (`javascript`), without the production worker protocol. Lezer
configures fenced parsers explicitly. Prism uses tokenize without HTML hooks.
Highlight.js uses TypeScript for TSX. Both lightweight adapters returned an
outer code style at the mixed TS probe. Native uses the shipped TS, JS,
JSX, Rust and JSON highlight queries as applicable, without injections,
locals or Markdown. It rebuilds from scratch. The experiment covers only
the listed fixtures and includes no packaging or grammar license audit.

On the M2 Pro with system WebKit 20621.3.11.11.3, Lezer marked the JSX
comment as a comment but reported an error on line 367 and on the minimal
JSX example. At JSON depths 1,000 and 2,000 the worker hit its stack limit
during the Lezer pipeline. The same cases completed on Node. Keep these
failures in any comparison. The native unfinished-comment probe returned
`variable`. These results leave the engine choice open.
