# M5 Virtualized Viewport Vertical-Slice Evidence (2026-12-07)

**Status:** Pure rope-backed vertical slice (`src/core/viewport.rs`) and 50 MiB
benchmark (`benches/m5_50mib_slice.rs`) measured locally on Windows 11 with
Rust `1.100.1`. This is core-plus-projection vertical-slice evidence for
[issue #51](https://github.com/blisspixel/noter/issues/51), not a full native
GPU paint, IME, or live screen-reader signoff. The production interactive GUI
limit remains 8 MiB until the complete M5 gate passes.

## Design summary

`noter::core::viewport::ViewportSlice` projects only the visible logical line
window plus bounded overscan (capped at `MAX_VIEWPORT_LINES = 512`) and a
bounded horizontal UTF-8 window per line (`DEFAULT_HORIZONTAL_WINDOW_BYTES = 8
KiB`, capped at `64 KiB`) directly from `ropey::Rope`:

- Zero full-document contiguous `String` materialization per frame.
- Bounded `O(visible lines)` accessibility text runs (`accessible_runs()`),
  replacing the 139,273-node whole-document AccessKit update bottleneck
  recorded in [M5_EDITOR_EVIDENCE.md](../M5_EDITOR_EVIDENCE.md).
- Exact bidirectional `(line, col) <-> source_byte` mapping rejecting mid-UTF-8
  and CRLF-split boundaries, verified against full-document coordinates on
  mixed CRLF/LF/CR, multibyte CJK, and combining sequences.
- Single source of truth: every edit still goes through
  `Document::apply_transaction` and `UndoHistory`.

## Release-profile measurements (Windows 11, Rust 1.100.1)

Command: `cargo bench --locked --bench m5_50mib_slice` (31 samples per cell,
median reported; 40 visible lines + 4 overscan above and below = 48 lines):

| Input | `project + a11y` median | `insert + project + a11y` median | Accessibility runs |
| --- | ---: | ---: | ---: |
| 1 MiB prose | 64.2 us | 73.1 us | 48 |
| 1 MiB short-lines | 37.1 us | 34.2 us | 48 |
| 1 MiB long-line | 2.2 us | 4.2 us | 1 |
| 8 MiB prose | 43.3 us | 45.9 us | 48 |
| 8 MiB short-lines | 30.2 us | 35.6 us | 48 |
| 8 MiB long-line | 2.2 us | 4.2 us | 1 |
| 50 MiB prose | 63.5 us | 49.0 us | 48 |
| 50 MiB short-lines | 38.2 us | 37.7 us | 48 |
| 50 MiB long-line | 2.3 us | 4.1 us | 1 |

## Additional bottleneck observed during 50 MiB measurement

When an edit keeps the exact `saved_byte_length` of a saved 50 MiB document
(for example replacing one ASCII byte with another ASCII byte),
`Document::apply_transaction` calls `fingerprint_if_saved_length()`, which
hashes the full 50 MiB rope with BLAKE3 synchronously (56.2 ms median on 50 MiB
prose). Length-changing typing skips the hash and completes in 49.0 us. Before
raising the production GUI file ceiling to 50 MiB in M5, same-length dirty
verification on large files should be deferred off the keystroke path (e.g.,
idle-deferred or revision-tracked) just like `WordCountTracker`.
