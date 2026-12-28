# Code views

This is the target contract for moving Files, Git and Markdown to windowed
rendering. The current public surface is in [src/index.ts](src/index.ts).
Migrate consumers independently. Keep the existing hooks working during the
transition, including their all-or-plain result for a group of documents.

## What identifies a result

| Owner | Identity | Lifetime |
| --- | --- | --- |
| View | Immutable snapshot of exact source text, with a fresh identity on replacement | While that revision is displayed |
| View | Selection or search range within one snapshot and side | Until explicitly mapped to another revision or cleared |
| Code kit | Exact text value, language and all output settings (grammar, theme and engine versions) | Shared within a bundle while in use or in the bounded cache |
| Worker client | Worker instance and a unique request number | Until completion, failure or cancellation |

The worker client keeps the computation key with the pending request. It
accepts a reply only from that instance for that request. Each subscriber
binds the result to its own current snapshot and language before rendering.
An edit invalidates that binding immediately, including the render before an
effect runs. Identical text can share colors across paths and sides. This
never authorizes a Git write or moves a discussion to another revision.
Git owns repository identity, blob or working copy revision and validation.

## Text and coordinates

Keep the original JS string intact. Offsets are zero-based UTF-16 code units.
Use half-open ranges `[from, to)` with integer endpoints inside the snapshot,
including its end. Never split a surrogate pair or CRLF. Byte-based parsers
convert positions once in the adapter, with a forward cursor or an index.
If conversion cannot preserve the source, render plain.

Index line starts once per snapshot. LF ends a line, as does CRLF. A lone CR
is content. Exclude terminators from display runs but preserve them on copy.
Empty input has one empty line. A final LF starts another empty line. Keep
line numbers, folding, comment rows and tab expansion out of source offsets.
Look up a line by index in constant time and an offset's line by binary search.

For `a😀\r\nβ\n`, starts are `[0, 5, 7]`, line contents occupy `[0,3)`,
`[5,6)`, `[7,7)` and copying `[1,6)` yields `😀\r\nβ`. Boundaries 2 and 4
are invalid. A style for the emoji covers `[1,3)`. Combining characters
remain in source order without normalization.

## Delivery and scheduling

1. Show source immediately. Ask for colors at document scope. Parse with full
   context even for a visible fragment inside a multiline comment. An isolated
   fragment has its own identity and cannot seed the full document's cache.
2. Share one in-flight calculation per key. A subscriber leaving releases
   only its interest. Drop unclaimed queued work, put visible work ahead of
   warm-up and discard obsolete completions. A synchronous parser can finish
   in its worker. A timeout or crash settles all its waiters and invalidates
   that instance. Keep failure limits and plain fallback.
3. Keep successful results in a bounded in-memory cache with eviction by
   recency. Charge retained source, indices, styles and runs. Oversized results
   can stay with active readers. Release subscriber references on replacement
   and unmount. Never cache failure or persist source to disk.
4. Transfer a line-to-run index with a final sentinel, ordered disjoint
   `(from, to, styleIndex)` runs in absolute source coordinates and a bounded
   palette. The adapter splits multiline styles at line ends. Text always
   comes from source slices. Uncovered gaps use the default style.
5. Check message identity, format version, buffer sizes and index endpoints
   on receipt. Check adjacent indices, range bounds, ordering and palette
   references before using each visible line. Invalid data yields plain source.
   Never decode every token in a message handler or reparse on scroll.

At 144 Hz the entire frame has 6.94 ms, at 120 Hz 8.33 ms and at 60 Hz
16.67 ms. Aim for under 1 ms of main-thread reply handling. Decode visible
rows first, leave rows plain if over budget and defer overscan. Measure
worker time, delivery, visible paint and scroll gaps separately in WebKit.
These are targets, not measurements.

## Consumer examples

* **Files** keeps one snapshot per read. If v2 replaces v1 at the same path,
  a late v1 reply cannot color v2. Switching from TS to TSX on v2 keeps its
  selection and requests new colors. Binary or truncated input stays marked
  as such by Files.
* **Git** projects both sides into one list of row pairs. A deletion has no
  right range. In `[A,B] → [A,C]` reuse A, unsubscribe from B and request C.
  Another view of B can still receive B. In `[A,A]` compute once and keep two
  independent selections. Changing layout only changes the projection.
* **Markdown** supplies a separate snapshot per code fence and its language.
  Copy from the fence source. A missing grammar, excessive size or parser
  failure leaves the code legible and selectable.

First separate reuse and cancellation from transport. Then introduce the
validated range representation with the chosen parser behind the same client.
Move Files and the Git views to indexed rows and migrate fenced code through
the shared renderer. Remove old adapters when their last callers move.
