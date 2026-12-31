# M5 Editor Gate Inputs and Measurement Protocol

**Prepared:** 2026-10-11

**Status:** Reproducible inputs and a current-adapter CPU measurement harness;
no complete editor performance or native accessibility gate has passed.

[Issue #51](https://github.com/blisspixel/noter/issues/51) tracks execution.
[ROADMAP.md](ROADMAP.md#one-week-feasibility-gate) owns the sequence, budgets,
and Go/Conditional go/No-go decision.
[DESIGN.md](DESIGN.md#92-m5-feasibility-gate) owns the architecture.

## Frozen inputs

Generate the full suite into a new empty directory:

```sh
python scripts/generate_m5_corpus.py --output .agent/m5-corpus-run --scale full
```

The seven profiles each have exact 1 MiB, 8 MiB, and 50 MiB variants, totaling
413 MiB in 21 files. The small preparation check uses `--scale smoke` and creates
seven 64 KiB inputs. File names record their actual size in KiB. Generation
refuses a nonempty output directory and exclusively creates each file.

| Profile | Purpose |
| --- | --- |
| `prose` | Ordinary English drafting and wrapped navigation |
| `short-lines` | Many hard lines, text-run count, and offscreen navigation |
| `long-line` | One hard line, horizontal scrolling, and bounded shaping |
| `mixed-eol` | Preserved CR, LF, and CRLF boundaries and accessible positions |
| `unicode-edge` | Combining sequence, wide characters, non-BMP emoji, and ZWJ sequence |
| `bidi-edge` | Mixed direction, digits, isolates, and caret/selection mapping |
| `markdown` | Source-backed headings, emphasis, lists, code, and local links |

Routine visual captures use `prose` and `markdown`. The two edge profiles are
explicit targeted tests; they do not replace ordinary English visual review.
These synthetic profiles are repeatable stress inputs, not a representative
sample of every user's documents or a Markdown conformance corpus.

[m5-corpus-v1.json](evidence/m5-corpus-v1.json) freezes every file's size and
SHA-256 plus the ordered-manifest digest:

```text
5ec139c17e08b577995cb83ed9968aa64d5ad8ad1cec9f51c123d97823b47ab9
```

Each file contains exactly one early, middle, and late literal-search marker,
with byte offsets in the manifest. The generator reuses the existing M1
exclusive repeated-file writer, marker strings, and manifest digest function.
The M1 corpus and its historical hashes remain unchanged. Regression tests
regenerate the full suite and compare it with the frozen manifest, then check
UTF-8, exact search offsets, English visual profiles, EOL boundaries, the
newline-free long line, and short-line lengths in the smoke suite. Changing
inputs requires a new versioned reference and explicit review.

## Measurement receipt

The next runner must record raw samples and the following fields together.
Generating inputs alone provides none of these observations.

| Observation | Required context and result |
| --- | --- |
| Provenance | Exact candidate commit and binary hash; command; release profile; locked dependency versions; clean/dirty source state |
| Environment | CPU, RAM, GPU/driver, OS/build, compositor/backend, monitor refresh, physical/logical scale, window dimensions, fonts, and power mode |
| Corpus | Generator version, scale, manifest digest, individual file hash, actual bytes, wrap mode, and measured view |
| Sampling | Warmup count, at least 30 raw samples for any percentile, timing unit, percentile method, failures/timeouts, and process/cache state |
| Launch | Process start to first editable painted frame; distinguish OS cache state and successful editing from file-size refusal |
| Input and scroll | Input event to presented paint, warm-scroll frame times, long-line horizontal scroll, and separately measured layout/worker time |
| Resource use | Peak and steady RSS, allocation/copy counts, cache limits, accessibility node/update counts, and accessibility inactive/active runs |
| Search | Early/middle/late marker and absent query, first-result latency, selected source byte range, reveal, cancellation, and stale-result rejection |
| Native semantics | Full-document read-all and offscreen native range select/reveal, edit actions, events, directional selection, IME preedit/commit/cancel, and candidate placement |

Use the existing M1 percentile implementation when reporting nearest-rank
percentiles. Include every sample and failed attempt; state any discarded
warmups before measurement. Core edit timing, screenshot timing, and
application-presented paint timing measure different things and must have
separate names and claims.

## Execution boundaries

1. Baseline the existing adapter on 1 MiB and 8 MiB inputs. Its normal 50 MiB
   refusal is a limit check, not a successful launch measurement. Do not bypass
   the production size guard to collect an apparent performance pass.
2. Use an isolated vertical slice for 50 MiB measurements. Keep the existing
   core as the only authority for edits, history, save, and recovery. Compare
   coordinate mapping and edit behavior against the reference model before
   evaluating frame budgets.
3. Measure the same inputs, hardware, fonts, and native semantics for each layout
   candidate. Pin candidate dependencies and inspect their features, licenses,
   advisories, binary size, and network capability before acceptance.
4. Require real NVDA, VoiceOver, Orca, and IME observations under the roadmap
   matrix. Headless AccessKit tree tests cannot establish native interoperability.
5. Keep M4-H1 ahead of expanded UI limits and M6. Preparation can run while native
   environments are pending, but no successful corpus generation or research
   result changes the current 8 MiB support claim.

The next deliverable is a measured current-adapter baseline and a bounded
semantic/layout prototype with raw receipts. A renderer or dependency switch
is a later evidence-backed decision; this input suite does not accept one.

## Current-adapter CPU runner

From a clean checkout, generate the frozen full corpus as above, then run:

```sh
python scripts/run_m5_cpu_baseline.py --corpus .agent/m5-corpus-run --output .agent/m5-cpu.json
```

The default matrix is ordinary English prose at 1 MiB and 8 MiB, wrapped and
unwrapped, with AccessKit inactive and active: eight fresh test processes. Each
process records one first editor-frame CPU duration, five discarded warmup
frames per idle/edit phase, and 30 ordered raw samples per phase. Select other
frozen profiles with `--profiles`, sizes in bytes with `--sizes`, and bounded
sample, warmup, and per-case timeout counts with their corresponding options.
The runner accepts no 50 MiB case and never raises the production editor limit.

The harness exists only under `cfg(test)` in `src/app/measurement.rs`. Cargo
builds the actual binary tests with `--locked --release`; the runner selects
exactly one optimized binary-test artifact, records its SHA-256, and requires
clean, unchanged source and matching frozen input bytes. Ordinary tests exercise
the same harness on small English and mixed-EOL/Unicode/control fixtures.

Each measured frame calls the actual `NoterApp::show_editor` path through egui,
including source/display projection, TextEdit layout and event handling,
source-to-core transaction creation, history recording, font observation of the
inserted ASCII character, and recovery scheduling in an isolated private test
store. Idle frames reuse current state. Edit frames replace the first ASCII byte
of the middle search marker, alternating `x` and `y` without growing the file.
Selection restoration occurs in a separate untimed frame before each input.
Outside the timer, the harness requires one new revision, the exact caret,
unchanged length, rope agreement, and available shared Undo. At phase end it
checks every non-target source byte and exact Undo to the preceding revision's
content and directional selection. AccessKit node counts describe each emitted update, not retained
tree size or real screen-reader cost.

The timer records monotonic wall elapsed around CPU-side `Context::run_ui`
work, not process or thread CPU time, ending before output inspection and
destruction. File load, application/context/store construction, selection setup,
assertions, tessellation, GPU work, output destruction,
native event delivery, compositor presentation, system fallback-font discovery,
and the rest of the application frame are excluded. First editor-frame CPU time
is a single observation, not a launch percentile. The fixed headless viewport
is 1200 by 760 logical points at scale 1 with bundled fonts. Clock-only raw
samples expose timer overhead; zero can mean clock quantization. Instrumentation
is not subtracted from durations, and no outliers are removed.
Each case uses a fresh worker with warmed in-process phases. OS caches are
uncontrolled; this runner makes no cold-cache observation.

Recovery work reached synchronously through `on_edited` remains inside the timer.
When due, this can include outcome polling, snapshot serialization, worker
dispatch, and inline persistence fallback. Background completion is not a
measured endpoint and can overlap later samples. This is an adapter diagnostic,
not an isolated layout microbenchmark.

Receipts retain source/tree, locked dependency hash, binary hash, build command,
host CPU/RAM/OS/toolchain context, each corpus hash, raw timings, revision
sequences, update counts, and the existing M1 nearest-rank summaries. A failed
or timed-out worker is retained as a failed attempt and stops sampling; it cannot
become a zero-duration success. Output is exclusive and never overwrites an
earlier receipt. Runner regressions cover artifact/input validation, wrong or
missing timings, inconsistent revisions and accessibility, timeout propagation,
environment restoration, and retained failures.

This establishes a repeatable CPU diagnostic subset for issue #51. Native
presentation, active screen-reader and IME matrices, memory/allocation evidence,
scroll/search measurements, the 50 MiB slice, and the final gate decision remain.

## Recorded Windows baseline

The [2026-10-12 receipt](evidence/m5-cpu-windows-2026-10-12.json) contains all
eight completed cases and every raw sample. It measures clean commit
`00edcdccc9b82e40d6bb9216bd87f6004ab44f50`, tree
`9e61171ced33e1430b9fc1a223b3df518530cd6d`, with binary SHA-256
`31b3db9219bfe8aad75110d20d5a041ba5af7a43c264d42f67c0884ae1901158`.
The receipt SHA-256 is
`461e862062ac6f3632a726547323039b6dc653cb664e1a936be18365b99d0a9d`.
Its timestamp records sampling start, not completion. Later documentation and
accessibility tests do not retroactively change the measured source identity.

Command, from that clean checkout:

```sh
python scripts/run_m5_cpu_baseline.py --corpus C:/GitHub/noter/.agent/m5-corpus-v1 --output C:/GitHub/noter/.agent/m5-cpu-windows.json
```

Host: Windows 11 build 10.0.26200, AMD Ryzen 9 5950X, 32 logical processors,
64 GiB RAM, local NTFS, Rust/Cargo 1.97.1, Python 3.14.7. The headless viewport,
bundled fonts, fresh-worker/warmed-phase protocol, and timing exclusions above
apply. GPU, monitor refresh, native accessibility, and power mode were not
measured or controlled; these numbers establish no native paint budget.

| MiB | Wrap | AccessKit | First frame ms | Idle p95 ms | Edit p95 ms | Edit p99 ms | Maximum edit update nodes |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | Off | Off | 9.489 | 2.411 | 15.076 | 17.152 | 0 |
| 1 | Off | On | 45.532 | 39.404 | 67.669 | 68.506 | 17417 |
| 1 | On | Off | 9.443 | 2.704 | 12.276 | 12.535 | 0 |
| 1 | On | On | 42.295 | 39.490 | 98.020 | 100.216 | 17417 |
| 8 | Off | Off | 46.509 | 19.200 | 148.691 | 148.774 | 0 |
| 8 | Off | On | 356.565 | 476.362 | 797.570 | 1067.594 | 139273 |
| 8 | On | Off | 53.359 | 21.232 | 199.595 | 202.670 | 0 |
| 8 | On | On | 404.558 | 569.479 | 673.534 | 701.639 | 139273 |

Whole-document accessibility updates are a measured bottleneck to investigate
in the M5 semantic/layout prototype. Do not disable accessibility or infer a
specific fix from timing correlation alone. Compare update count, exact text,
selection, and native range operations on the same frozen inputs.

### Refreshed 2026-12-07 Windows baseline (`eframe` 0.38.0, Rust 1.100.1)

The [2026-12-07 receipt](evidence/m5-cpu-windows-2026-12-07.json) repeats the
exact same eight-case protocol on clean `main` commit
`c34b7356ef023874c9cc8df474b81e7b1ffb768a`, tree
`83ec15eeb66fde42541a6c3c333bc5fdb6cc6f91`, binary SHA-256
`b9a7f62f3e1da81f2cf4d7f5e6d83db87938670b2d9c1102186d7a0ffea20750`, receipt
SHA-256 `1c5e0e210b15b1c871340dce6727aef6b588fa5dd7e79e9daed399e3ba57af2c`, on
Windows 11 build 10.0.26300 (same AMD Ryzen 9 5950X, 64 GiB RAM, local NTFS,
Rust/Cargo 1.100.1, Python 3.15.0):

| MiB | Wrap | AccessKit | First frame ms | Idle p95 ms | Edit p95 ms | Edit p99 ms | Maximum edit update nodes |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | Off | Off | 8.398 | 2.096 | 11.162 | 11.459 | 0 |
| 1 | Off | On | 39.991 | 39.045 | 67.394 | 68.132 | 17417 |
| 1 | On | Off | 9.848 | 2.427 | 12.721 | 14.620 | 0 |
| 1 | On | On | 44.978 | 39.230 | 75.282 | 77.888 | 17417 |
| 8 | Off | Off | 62.776 | 26.688 | 139.217 | 141.023 | 0 |
| 8 | Off | On | 321.664 | 482.772 | 538.594 | 642.237 | 139273 |
| 8 | On | Off | 58.840 | 26.205 | 142.460 | 146.422 | 0 |
| 8 | On | On | 332.703 | 454.316 | 501.231 | 517.218 | 139273 |

Across the four 8 MiB cases (30 raw samples per case, where nearest-rank p99 is
the sample maximum and p95 is the second-largest sample, spanning an OS build
update from Windows 11 10.0.26200 to 10.0.26300 alongside `eframe` 0.38.0 and
Rust 1.100.1), the AccessKit-enabled cases improved by roughly 26% to 28% at the
median (unwrapped p95 797.570 to 538.594 ms; wrapped p95 673.534 to 501.231 ms)
and wrapped non-AccessKit p95 dropped from 199.595 to 142.460 ms, while plain
unwrapped non-AccessKit (148.691 to 139.217 ms, ratio 0.936) showed no
statistically separable change. Maximum edit update node count remains 139,273,
confirming that virtualized visible-window projection and bounded accessibility
remain necessary for the M5 gate.

## Linux ARM64 baseline on 2026-12-26

On `80ca9b6`, the [first run](evidence/m5-cpu-linux-arm64-2026-12-26-first.json)
overlapped local checks. The [repeat](evidence/m5-cpu-linux-arm64-2026-12-26.json)
ran after those checks on an ASUS Zenbook A14 UX3407NA, Omarchy 4.6.3-1,
Btrfs and Rust 1.101.0. Both used the default prose cases, five warmups
and 30 samples per phase. The headless viewport used one pixel per point,
independent of the desktop scale of 1.5. OS cache state was uncontrolled.

| Prose | Wrap | Edit p95 without AccessKit (ms), repeat | Edit p95 with AccessKit (ms), repeat |
| --- | --- | ---: | ---: |
| 1 MiB | Off | 6.01 | 15.63 |
| 1 MiB | On | 6.04 | 15.48 |
| 8 MiB | Off | 53.59 | 154.56 |
| 8 MiB | On | 53.23 | 152.48 |

At 8 MiB the idle p95 with AccessKit also exceeded 114 ms in both wrap
modes. Measure the cost of rebuilding accessible text separately before
choosing a new layout engine. These CPU samples establish neither native
input-to-paint latency nor assistive technology behavior. #51 stays open.

Use a fresh output path for every run. An intervening run using tmpfs
for temporary recovery state exited 101 on the first case without samples.
On this host both successful runs used a private directory on Btrfs.

```sh
mkdir -p -m 700 .agent/tmp
export TMPDIR="$PWD/.agent/tmp"
python scripts/generate_m5_corpus.py --scale full --output .agent/corpus
python scripts/run_m5_cpu_baseline.py --corpus .agent/corpus --output .agent/repeat.json
```

## Six more Linux ARM64 profiles on 2026-12-26

All 48 cases completed on `5f5b41e` using the same optimized test binary.
Repeat the preceding command with `--profiles PROFILE --samples 30 --warmup 5`
and a fresh output file per profile. Results are headless Text Mode edit
p95 in milliseconds. Each pair shows wrap off / on. The profile links
include exact corpus and binary hashes, source tree and raw measurements.
Machine load and OS caches were uncontrolled.

| Profile | 1 MiB | 1 MiB with AccessKit | 8 MiB | 8 MiB with AccessKit |
| --- | ---: | ---: | ---: | ---: |
| [bidi-edge](evidence/m5-cpu-linux-arm64-2026-12-26-bidi-edge.json) | 6.04 / 6.79 | 15.54 / 15.79 | 53.08 / 53.97 | 153.04 / 156.30 |
| [long-line](evidence/m5-cpu-linux-arm64-2026-12-26-long-line.json) | 120.06 / 119.34 | 125.01 / 124.74 | 904.72 / 867.89 | 928.79 / 913.75 |
| [markdown](evidence/m5-cpu-linux-arm64-2026-12-26-markdown.json) | 7.72 / 8.05 | 25.11 / 25.72 | 68.49 / 67.26 | 195.64 / 196.56 |
| [mixed-eol](evidence/m5-cpu-linux-arm64-2026-12-26-mixed-eol.json) | 14.72 / 14.97 | 27.68 / 26.43 | 123.27 / 123.28 | 221.36 / 220.73 |
| [short-lines](evidence/m5-cpu-linux-arm64-2026-12-26-short-lines.json) | 10.68 / 10.61 | 39.35 / 38.02 | 92.11 / 90.63 | 456.93 / 462.92 |
| [unicode-edge](evidence/m5-cpu-linux-arm64-2026-12-26-unicode-edge.json) | 5.97 / 7.02 | 15.92 / 16.36 | 56.75 / 56.29 | 143.22 / 146.52 |

The 8 MiB long line exceeds 860 ms in every configuration. Disabling
AccessKit alone cannot address that case. Short lines show a different
pattern, exceeding 450 ms with AccessKit versus under 95 ms without it.
Measure long-line shaping and accessible node generation separately.
Completing a bidi timing case says nothing about text or caret correctness.
The [Wayland size checks](evidence/linux-arm64-native-2026-12-26.md)
confirm the existing 8 MiB refusal boundary on a 50 MiB fixture.

## Accessible text fidelity

Active headless tests reconstruct the named editor's ordered child `TextRun`
values and compare them with the canonical LF source display projection. They
cover wrapped English, mixed line endings, combining/wide/non-BMP characters,
and the frozen bidi-edge line, while asserting unchanged document bytes.
These bundled-font tests pass and remain active in ordinary CI.

[Issue #60](https://github.com/blisspixel/noter/issues/60) separately reports
native AT-SPI RTL duplication (74 source characters versus 83 exposed). This
is not fixed by the bundled-font checks. A separate local-font fixture now
reproduces duplication in the actual editor's AccessKit TextRuns: 52 expected
characters become 59 with the identified Arial fallback. The
[negative receipt](evidence/m5-rtl-font-2026-10-12.json) records exact source,
binary, font hashes, environment, command, and the retained equality failure.
This headless observation supports a font/shaping cause; it is not a native
AT-SPI interoperability observation or a repair.

The local-font test is explicitly ignored by ordinary CI because its identified
system font is not redistributed. It requires `NOTER_M5_RTL_FONT`, reads through
the existing bounded font loader, validates coverage of every tested RTL
character, and keeps source equality as the repair criterion. This narrow
environment-dependent exception applies only to the additional reproduction;
the bundled-font RTL test stays active. Run it explicitly on Windows:

```powershell
$env:NOTER_M5_RTL_FONT = 'C:/Windows/Fonts/arial.ttf'
cargo test --locked --bin noter app::measurement::local_font_rtl_accessible_text_runs_match_source_projection --all-features -- --exact --ignored --nocapture
Remove-Item Env:NOTER_M5_RTL_FONT
```

With the receipt's font, exit 101 and the 52-versus-59 mismatch are retained
negative evidence. A pass with another font does not establish a repair.
Any proposed repair must pass this same identified fixture and native text,
caret, selection, and editing checks before the exception is removed.
Track the upstream
[RTL shaping defect](https://github.com/emilk/egui/issues/8576) and proposed
[cluster correction](https://github.com/emilk/egui/pull/8698); these remain open
as of 2026-10-12, and no dependency switch or patch is accepted here.

The per-script fixtures let Linux users supply separate Hebrew and Arabic
fonts while the mixed fixture still requires both scripts. Each fixture
checks coverage of its own sample. On Linux ARM64 with epaint 0.38.1, run
these headless Text Mode checks with the corresponding local Noto fonts.

```sh
NOTER_M5_RTL_FONT=/usr/share/fonts/noto/NotoSansHebrew-Regular.ttf cargo test --locked --bin noter --all-features app::measurement::local_font_hebrew -- --ignored --nocapture
NOTER_M5_RTL_FONT=/usr/share/fonts/noto/NotoSansArabic-Regular.ttf cargo test --locked --bin noter --all-features app::measurement::local_font_arabic -- --ignored --nocapture
```

Both commands failed as expected on 2026-12-26. AccessKit exposed 7
characters for 4 Hebrew letters and 10 for 5 Arabic letters (#60). The
Hebrew click test (#69) used the painted boundary between the two rightmost
letters of U+05E9 U+05DC U+05D5 U+05DD. The editor reported zero-based
offset 3 instead of 1. It inserted Z after U+05D5 and Backspace removed
U+05D5 instead of U+05E9. Undo restored the exact source after each edit.
The active Latin control passed. These tests do not measure native caret
painting, screen readers, Markdown Mode or saved files.

The fixtures print the font BLAKE3 hashes. This run used Hebrew
`b00fae67eaeac6f3429ae83a4590920f8efc6bc29ff93764cb98f38aa13773b7`
and Arabic
`2586f413a5775f03b2f2ed2a9c63cc97351ba6f6b4e8ad0cb042be1c7ddefec6`.

**2026-12-27 follow-up on epaint 0.38.1 (#60, #69).** Linux ARM64,
Noter `9865cbfdf7ab36c9aa94bc3180969eaf55848e22`, the two fonts and
commands above. The locked build repeated both count failures and the
offset-3 Hebrew edit. The Latin click and Undo control passed.

A disposable source archive used a local Cargo override for epaint 0.38.1.
Only the three cluster-range changes inside `layout_shaped_run` from
[egui PR 8698](https://github.com/emilk/egui/pull/8698) at
`47158b2d385ccf657a85dc94f74feb2cd6954165` were applied. The current buffer
API supplies direction through `glyph_buffer.direction()`. The resulting
`text_layout.rs` SHA-256 was
`8ce714112404186a84760a840afabdc057a7e805d137c716db45e1e4dd2610df`.
The experiment excluded the unrelated word-navigation changes. A second
run logged decimal Unicode scalars immediately after collecting the synthetic
editor text, before comparing it with the source projection.

| Sample | Source scalars | Experimental accessible scalars | Locked count | Experimental count |
| --- | --- | --- | --- | --- |
| Hebrew | 1513 1500 1493 1501 | 1501 1493 1500 1513 | 7 | 4 |
| Arabic | 1605 1585 1581 1576 1575 | 1575 1576 1576 1581 1585 1605 | 10 | 6 |

The Hebrew run reversed logical order despite matching the expected length.
Arabic repeated U+0628. Insertion and Backspace still used offset 3 at the
painted Hebrew boundary for offset 1. Keep both failures open. Evaluate
logical text order and visual hit testing independently on the next candidate.
No patch or font is shipped.

An isolated local experiment applied only the proposed continuation-cluster
change from upstream revision `27ded9ed3ccc6bdab5b1caef2fcec10fbf8c8985` to
registry epaint 0.35.0. With the same identified font, it reduced the accessible
count to 52, but source equality still failed: eight scalar positions differ,
with the tested Hebrew and Arabic runs reversed. The
[exploratory receipt](evidence/m5-rtl-cluster-experiment-2026-10-12.json)
retains the dirty-checkout status, exact product and dependency diffs, binary
and font hashes, numeric scalar differences, and failing result. Equal lengths
alone would accept incorrect accessible text. This partial upstream change is
not a repair for Noter's source-equality contract; no vendor code, manifest
override, or dependency change is included in the product.

### Invalid shaped-text cursor and word deletion

The same identified Arial font also exposes an oversized widget cursor after
clicking past a short RTL line: the nine-scalar source produces cursor index
ten. Ctrl+Backspace then reaches egui 0.35's unchecked previous-word subtraction
and panics with overflow checks enabled. This is an input-adapter failure,
separate from accessible-text duplication. The earlier source-preservation
assertions did not exercise this keyboard path.

Both bounded buffer implementations now validate the cursor before calling the
upstream previous-word helper. An invalid position repairs to the actual display
end and deletes nothing. A subsequent command from a valid position follows the
existing word-boundary behavior. This shared guard also covers active Markdown blocks and bounded Find fields. It does not
repair shaping, general bidi navigation, or accessible-text order.

Active portable regressions assert exact unchanged bytes for oversized cursors,
including empty input, multibyte/wide/combining/control characters and mixed
line endings. Golden valid deletions preserve the surrounding source and its
line endings. The additional explicitly invoked local-font input fixture tests
real Text Mode mouse/key events with Windows Ctrl+Backspace, Unix Ctrl+W and
macOS Option+Backspace policies, separate and batched input, revision counts,
and exact shared Undo/Redo. These are headless event-policy checks on the host,
not native Linux/macOS keyboard interoperability evidence. The licensed font
is not redistributed; this fixture is narrowly ignored in ordinary CI while
the buffer regressions remain active.

```powershell
$env:NOTER_M5_RTL_FONT = 'C:\Windows\Fonts\arial.ttf'
cargo test --locked --bin noter app::measurement::local_font_rtl_word_delete_preserves_source_and_undo --all-features -- --exact --ignored --nocapture
Remove-Item Env:NOTER_M5_RTL_FONT
```

Issue #60 remains open for accessible source equality and native caret,
selection, and editing acceptance. The guard is later source work and is not
included in the published beta.2 artifacts.

The [before/after receipt](evidence/m5-rtl-word-delete-2026-10-12.json) records
the exact test-only addition to the unguarded candidate, its overflow failure,
the clean guarded source and binary, twelve passing event cases, and the
unchanged 52-versus-59 accessibility failure in that same guarded binary.

## Terminal rope search (#142)

At `494501f` on Linux ARM64 with Rust 1.101.0, run
`cargo bench --locked --bench m5_50mib_slice`. The Find fixture uses repeated
CRLF lines with a single final Kelvin-sign match. The same precompiled
case-insensitive literal searches from byte 1 in both paths. Each iteration
checks the range, ordinal, wrap state and total against contiguous search.
Medians of 11 iterations include snapshot construction on the old path.

| Source | Snapshot (µs) | Streaming (µs) |
| --- | ---: | ---: |
| 1 MiB | 118.6 | 112.6 |
| 8 MiB | 1052.4 | 957.8 |
| 50 MiB | 24769.9 | 5827.0 |

These are core scan times for one late match. Dense matches, query
compilation, screen rendering and perceived latency are separate costs.
The scan is still synchronous. The window retains possible partial matches
using the maximum UTF-8 width of the query's scalar count for simple folding.
The window flushes after 32 KiB plus that width, rounded up to a rope chunk.
Committed matches advance the next scan beyond any overlap.

Targeted cargo-mutants 27.1.0 on the `src/core/search.rs` diff from
`7c15f80` to `b783bc1` caught 27 mutants. Three failed compilation because
`SearchNavigation` has no Default implementation (E0277). None survived or
timed out. This local check used `--in-diff`, `--cargo-arg=--lib` and the
`core::search` test filter. The full CI mutation gate remains separate.
