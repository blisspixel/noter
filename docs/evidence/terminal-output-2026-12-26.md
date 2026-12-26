# Terminal row output on Linux ARM64

For [#155](https://github.com/blisspixel/noter/issues/155) the full-frame
control was the debug build of `7d975b5` and the incremental build was
`0d2b82f`, both using the locked dependencies and Rust 1.101.0 on Omarchy.
The intervening native-newline test fix has no runtime effect.

Build each checkout with `cargo build --locked` and pass the two binary paths
to [the measurement script](../../scripts/measure_tui_output.py). Use a
private persistent temporary directory on Linux hosts with tmpfs at /tmp.

```sh
mkdir -p -m 700 .agent/tmp
export TMPDIR="$PWD/.agent/tmp"
NO_COLOR=1 python scripts/measure_tui_output.py "$CONTROL" "$CANDIDATE"
env -u NO_COLOR python scripts/measure_tui_output.py "$CONTROL" "$CANDIDATE"
```

Each pseudo-terminal opens a 200-line fixture, types 40 individual letters,
moves down to the bottom of the viewport, then scrolls 20 lines. The driver
waits for each cursor trailer and checks all styled row bytes and the cursor
after each step against the full renderer. All 80 frames at 80x24 and 116
frames at 200x60 matched in both color modes.

| Size | Action | Median bytes before / after, no color | Total bytes before / after, no color | Median bytes before / after, color |
| --- | --- | ---: | ---: | ---: |
| 80x24 | Type | 2436 / 234 | 97440 / 9482 | 2439 / 234 |
| 80x24 | Move | 2437 / 131 | 46296 / 2482 | 2440 / 131 |
| 80x24 | Scroll | 2437 / 2223 | 48740 / 44674 | 2440 / 2223 |
| 200x60 | Type | 13236 / 474 | 529440 / 19202 | 13239 / 474 |
| 200x60 | Move | 13237 / 251 | 728028 / 26784 | 13240 / 251 |
| 200x60 | Scroll | 13237 / 12843 | 264740 / 256860 | 13240 / 12843 |

Typing exceeds the proposed fivefold threshold. Scrolling changes almost
the whole viewport, so savings are much smaller. Totals include periodic
full redraws. These measurements cover output volume. They do not measure
SSH latency, physical display tearing, terminal emulator width differences
or renderer CPU time. No mode negotiation or terminal query is introduced.
Synchronized output and width handling remain open for separate evaluation.
