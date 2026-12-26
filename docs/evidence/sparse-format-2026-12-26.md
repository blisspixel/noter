# Sparse Markdown formatting on Linux ARM64

For [#163](https://github.com/blisspixel/noter/issues/163), the control is
`d7b8649`. The candidate adds bounded original-coordinate edits to that
formatter. Both use Rust 1.101.0 release libraries on an ASUS Zenbook A14
UX3407NA running Omarchy Linux ARM64. Reproduce the source and timing
comparison with the same benchmark file on each revision:

```sh
cargo bench --locked --bench markdown_quality_latency -- --sparse
```

Five warmups precede 100 trials per case. Each starts with a fresh document
and history, a backwards selection from EOF to zero, Portable GFM and all
rules. Proposal timing includes semantic checks and diff creation. Apply
includes history recording. Exact candidate, apply, undo, restored selection
and redo checks run outside the timers. p95 is sorted sample 95 of 100.
Seed 163 uses fixed-width lines with evenly spaced trailing spaces.
Adjacent replaces the final space with LF. Unchanged has no apply phase.

Each cell reports control / candidate. Peak bytes are additional live
allocation requests during the named phase, sampled on the last trial
using a local single-threaded System allocator wrapper with a high-water
counter reset before each phase. The wrapper counted Rust allocation
layouts and realloc size changes, excluding allocator overhead, native
allocations and RSS. Timings below include that instrumentation. The
checked-in benchmark runs without the wrapper and reports counts and times.

| Case | Input B | Edits | Retained B | Proposal peak B | Apply peak B | Proposal p95 ns | Apply p95 ns |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| tiny | 1037 | 1 / 2 | 2060 / 2 | 26681 / 26745 | 5548 / 3554 | 6875 / 6614 | 6042 / 5625 |
| medium | 65549 | 1 / 2 | 131084 / 2 | 860249 / 860313 | 207948 / 5602 | 315314 / 310783 | 340367 / 321148 |
| large | 1048333 | 1 / 2 | 2096652 / 2 | 9937505 / 9937569 | 3279436 / 7650 | 5935193 / 6479051 | 5504618 / 5203470 |
| seed2 | 65538 | 1 / 2 | 65538 / 2 | 860220 / 860284 | 109634 / 5602 | 332033 / 331461 | 173855 / 164636 |
| seed8 | 65544 | 1 / 8 | 114696 / 8 | 860226 / 860354 | 184392 / 15208 | 337503 / 334429 | 297085 / 287085 |
| seed32 | 65568 | 1 / 32 | 127008 / 32 | 860250 / 860762 | 202848 / 41344 | 340679 / 339846 | 326877 / 325731 |
| dense | 66560 | 1 / 1 | 131968 / 131968 | 2196506 / 2198554 | 208160 / 208160 | 623338 / 619223 | 338752 / 343856 |
| adjacent | 65541 | 1 / 1 | 2 / 2 | 860231 / 860295 | 3490 / 3490 | 350836 / 349117 | 1094 / 1094 |
| unchanged | 65536 | 0 / 0 | 0 / 0 | 206904 / 206904 | n/a | 74948 / 75000 | n/a |

All sparse cases at or above 64 KiB reduced retained source by at least
3,969 times. This is source accounting only. The verified candidate,
parser and preview still dominate peak proposal memory. The largest
proposal was slower in this run, so these measurements support no general
speedup claim. Dense edits retain the original single replacement.
A second dense comparison in reverse order measured proposal p95 of
624,795 / 625,056 ns and apply p95 of 344,586 / 339,742 ns. Neither
comparison crossed the 10 percent regression threshold.

Regression tests also cover a nearly full history, a stale proposal,
mixed endings, directional selection, multibyte text, repeated blanks,
front matter, hard breaks, opaque code, BOM preservation, cancellation,
idempotence and the metadata and count boundaries.
