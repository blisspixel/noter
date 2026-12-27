# Changelog

All notable project changes are recorded here. Noter has not published a stable
release. Prerelease changes move from Unreleased to a dated version only when
that candidate is frozen for publication.

## Unreleased

- Reuse match counts and sparse checkpoints for repeated desktop Find
  navigation. Clear stale replacement feedback when the query changes (#142).

- Avoid rescanning an unbroken prefix at every rope chunk during idle
  Unicode word counting.

- Page through terminal Markdown diagnostics by the number of visible
  findings. Keep the format preview's first row number accurate after a
  terminal resize.

- Check Linux socket creation during terminal editing, offline update status
  and window startup. Reject selected network dependencies in CI (#153).

- Stream terminal Find over rope chunks without copying the whole document
  for each search. Preserve case folding, global match counts and wrapping
  across chunk boundaries (#142).

- Add local-font tests for RTL accessible text and Hebrew click placement
  (#60, #69). Both defects remain open.

- Separate appearance, Markdown diagnostics, status, editing commands,
  and desktop test modules without changing the editor behavior (#145).

- Reject ambiguous release responses, draft updates and repeated binary
  markers in checksum filenames before installing an update (#53).

## 0.1.0-beta.2.6 - 2026-12-26

- Evaluation build with unsigned installers. Keep backups and avoid RTL
  editing until caret and accessibility issues #69 and #60 are resolved.
  Linux ARM64 requires a source build. Windows MSI sequence advances to
  `0.0.10` with the same upgrade code. The native recovery matrix and
  editor feasibility gate remain open for beta.3.

- Send changed terminal rows between full repaints. At 200x60 the median
  typed character used 474 bytes of output in the local PTY comparison
  (#155). Successful Markdown fixes and formatting update the status line.
- Add an optional [Rain on Paper example](docs/THEMES.md#try-rain-on-paper).
  Keep long local theme names inside the toolbar with a Custom button
  and the full name on hover (#166).
- Review Markdown findings with F3 in the terminal, jump to a line or
  apply one safe fix. F4 previews formatting with explicit confirmation
  and single-step Undo (#144).
- Reduce Undo storage for sparse Markdown formatting by keeping up to 64
  separated source edits together in one verified transaction (#163).
- Exercise Linux binary installer fixtures on ARM64 hosts and verify that
  unsupported Linux ARM64 binary installs stop before downloading.
- Confirm that clean and modified windows stay responsive on a hidden
  Hyprland 0.57.2 workspace (#44).
- Refresh the Rust toolchain to 1.101.0, libc to 0.2.192, rustix to 1.1.7,
  thiserror to 2.0.24 and the pinned CI installer to v2.91.7. Regenerate
  the license inventory and review the four native demo captures again.

## 0.1.0-beta.2.5 - 2026-12-22

- Candidate `0.1.0-beta.2.5` (Windows MSI package sequence `0.0.9`, upgrade code
  `04EFB570-9D04-49E1-B908-F5CEBD979E1B` unchanged): regenerate
  `THIRD-PARTY-LICENSES.html` and release/installer metadata, and address
  pre-release audit findings by enforcing matching filename tokens in
  `scripts/install.sh` `.sha256` sidecars, short-circuiting `>1 MiB`
  Markdown quality passes before copying the rope and debouncing >64 KiB GUI
  status-bar checks by 200 ms (`src/app.rs`), taking the earliest remaining
  timer deadline in `WordCountTracker` (`src/core/word_count.rs`), rejecting
  all terminal-unsafe scalars and clearing prompt input on TUI Save As paste
  (`src/tui/mod.rs`), validating Windows `SystemRoot` before resolving
  `explorer.exe` (`src/user_themes.rs`), clamping >512-line Myers fallback hunk
  line numbers (`src/core/markdown_quality.rs`), and replacing the stale
  prerelease version hint in `scripts/install.ps1`.

- Unify Unicode UAX #29 (`unicode-segmentation`) word boundaries, counting,
  and navigation across `src/core/word_count.rs`, `src/core/navigation.rs`,
  `src/tui/mod.rs`, and the GUI editor, with bounded 16 KiB invariant-context
  incremental recounts, streaming 8 KiB rope scans, ASCII-run collapsing for
  oversized unbroken runs, NFC/NFD invariance preserving source bytes, and an
  exhaustive soundness proof across all 20 UAX #29 `Word_Break` classes (#125).
- Upgrade `Format Markdown...` line diffing (`compute_line_diff`) to Eugene
  Myers' `O((N + M) * D)` shortest edit script algorithm (`MAX_MYERS_EDIT_DISTANCE = 512`)
  with reconstructive/optimal proptests, harden `Format Markdown` diff previews
  (blank-line markers, trailing space/tab visualization, control/bidi escaping,
  and 240-scalar caps), offload status-bar `Markdown checks` above 64 KiB to the
  non-blocking background worker (routing all sizes through `analyze_quality`
  with explicit `>1 MiB` reporting), and add an Obsidian-style preservation
  fixture covering YAML front matter, wikilinks, embeds, and callouts (#54).
- Replace the misleading Unix retained-sibling removal CTA with an
  inspect-only `Retained save siblings` dialog showing sanitized basenames and
  `Copy path`, while preserving verified handle cleanup on Windows (#59).
- Document Apple Silicon ARM64 (`aarch64-apple-darwin`, M1-class hardware) as
  the intended macOS baseline in requirements, installation, and manual
  test-matrix docs while keeping native hardware verification pending (#53).
- Harden `open_themes_folder` (path validation, symlink/non-directory refusal,
  pinned Windows `explorer.exe` and macOS `/usr/bin/open` paths, Unix child
  reaper thread), reject multi-line and trailing-token `.sha256` sidecars in
  `parse_sha256_sidecar`, `scripts/install.sh`, and `scripts/install.ps1`, and
  update pinned `taiki-e/install-action` workflows to v2.91.5.
- Keep selection and total word counts on one revision after Replace All
  and Undo. Label an older total until the idle recount finishes (#134).
- Share the rope line index in the terminal, stream search highlights and
  reject oversized prompt input. Explain Unicode Find limits in both views.
- Check macOS and Linux install roots before downloads or builds. The
  `--check` preview now checks the same existing directories, identifies
  refused ancestors and prints the binary destination (#137).
- Ignore local downloader defaults during POSIX release installs. Preserve
  existing Windows update backups and report failed restoration accurately.
- Keep the default Dark view in the README and move the other three views
  to the [theme gallery](docs/THEMES.md#screenshots) (#138).
- Refresh locked dependencies including egui 0.38.1 and the license
  inventory.
- Update Unicode segmentation to 1.14.0 and Serde to 1.0.230. Windows mutation jobs check for unzip before installing cargo-mutants.

## 0.1.0-beta.2.4 - 2026-12-08

- Update dependencies (`blake3` 1.8.9 removing `arrayref` and fixing AVX2/AVX-512
  overreads, `windows-sys` 0.101.0, `regex` 1.13.2, `thiserror` 2.0.21,
  `unicode-width` 0.2.3, `proptest` 1.12.0, `libc` 0.2.191, `xattr` 1.7.0),
  regenerate `THIRD-PARTY-LICENSES.html`, and identify candidate
  `0.1.0-beta.2.4` with Windows MSI package sequence `0.0.8` (upgrade code
  `04EFB570-9D04-49E1-B908-F5CEBD979E1B` unchanged).
- Measure terminal cell widths per extended grapheme cluster in
  `src/core/terminal_text.rs` and `src/tui/mod.rs` (handling emoji ZWJ
  sequences, skin-tone modifiers, VS16, keycaps, and regional flags while
  splitting any cluster containing terminal-unsafe controls) and add shared
  `escape_terminal_text` escaping for CLI theme and updater error paths (#123).
- Harden platform, trust-kernel, TUI, updater, and installer safety across
  three independent audit rounds: make `unix_restore_terminal_on_terminate`
  one-shot via `AtomicU8` CAS (`crates/noter-platform`), bind `CONIN$` to
  `STD_INPUT_HANDLE` in `windows_attach_parent_console` so interactive
  `noter update --install` prompts work in Windows release builds (and bound
  stdin confirmation reads to 256 bytes), add reparse-point and null-pointer
  guards plus trailing-space DOS device stem rejection on Windows, replace
  remaining bare `File::open` calls in `src/core/fs_storage.rs` with
  `open_existing_no_follow`, prevent bare CR insertion directly before LF from
  coalescing into CRLF or panicking in mixed-ending documents
  (`src/core/line_endings.rs`, `src/bounded_text_input.rs`), fix crash recovery
  and `Document::from_bytes_with_bom` for `Bom::Absent` documents starting with
  `U+FEFF`, disable `ropey`'s `unicode_lines` feature to enforce Noter's exact
  CR/LF/CRLF model in `viewport.rs`, fix `O(N^2)` analysis/formatting hot spots
  and code/HTML opaque masking in `src/core/markdown_quality.rs`, guard
  non-boundary offsets in `WordCountTracker::apply_transaction`, consume
  ECMA-48 OSC/DCS/APC/PM terminal replies and require final byte `M` for SGR
  scroll wheel events in `src/tui/input.rs`, canonicalize `current_exe()` in
  `src/updater.rs` so macOS Homebrew symlinks are detected instead of
  overwritten, harden `CurlTransport` (`-q`, pinned Windows `System32` tool
  paths, `--proto-redir =https`, `--max-redirs 5`, concurrent stderr drain,
  drop-guarded child reaping, atomic Unix `0o700` staging, depth-aware RFC 8259
  JSON tag parsing), validate release tags and checksum sidecars in
  `scripts/install.sh` and `scripts/install.ps1` against URL traversal,
  malformed sidecars, and non-regular extracted binaries, and harden
  `user_themes` (`open_existing_no_follow`, bounded directory scan, UTF-8 BOM
  support).
- Refine GUI and TUI ergonomics and README clarity: cache `Markdown Diagnostics`
  error states per `(serial, revision, rules)` with dialog-close/document-switch
  cancellation, fix FR-117 sticky formatting edge cases (`**hel|lo**`, IME
  commits, non-empty selection clearing, `***` exit, invalid CommonMark
  synthesis), pass O(1) exact line counts (`counts().total() + 1`) into
  `GoToLineDialog`, add rope-native TUI word/line/page navigation preserving
  display columns across tabs/wide/ZWJ clusters, add `Escape` + focus
  restoration across floating dialogs, refreshable green/red diff previews in
  `Format Markdown`, rule tooltips and wrapped rows in `Markdown Diagnostics`,
  clickable status-bar Markdown checks, `Replace All` confirmation counts,
  persistent TUI save-pause warnings, expanded 36-pair WCAG contrast validation,
  calmer world-row digital rain, and a streamlined `README.md` with four
  refreshed native screenshots.
- Implement M6 Markdown quality engine (`src/core/markdown_quality.rs`) covering
  the ratified CommonMark 0.31.2 + GFM subset (`strikethrough`, `tables`,
  `tasklists`), BOM and YAML/TOML front matter preservation, bounded/cancellable
  revision-tagged diagnostics (`MD001`, `MD009`, `MD012`, `MD018`, `MD037`,
  `MD040`, `MD042`, `MD047`) with independent per-rule toggling and safe fixes,
  and explicit deterministic semantic-equivalence-verified `Format Document`
  wired into `Edit > Format Markdown...` (diff preview, stale-revision check,
  1-step Undo) and `View > Markdown Diagnostics...` (async cancellable worker
  above 64 KiB, per-rule toggles, per-finding safe Fix buttons) (#54).
- Add M5 rope-backed virtualized viewport slice (`src/core/viewport.rs`) with
  O(visible lines) bounded projection and accessibility runs, bidirectional
  `(line, col) <-> source_byte` mapping, and 50 MiB benchmark evidence
  (`docs/evidence/m5-viewport-slice-2026-12-07.md`, 63.5 us prose
  project+a11y and 48 runs vs 139,273 whole-document AccessKit nodes) (#51).
- Implement FR-117 sticky formatting state (`ActiveFormattingState` in
  `src/core/markdown.rs` wired into `src/markdown_ui.rs`) so toggling Bold,
  Italic, Strikethrough, or Inline Code at an empty selection records virtual
  intent without emitting empty `****` pairs, carries cleanly across Enter and
  horizontal whitespace, synthesizes balanced delimiters upon printable
  insertion, and steps cleanly past closing delimiters when toggled off (#52).
- Draft `docs/adr/0007-unix-retained-save-cleanup.md` (Proposed) analyzing
  owner-only private parent verification vs private staging vs current manual
  cleanup for Unix retained save siblings (#59).
- Fix `.github/dependabot.yml` (remove unsupported `semver-major-days` under
  `github-actions` cooldown) and switch `.github/workflows/dependency-auto-merge.yml`
  from restricted public-repo `pull_request_target` to a checkout-free
  `workflow_run` trigger (#116).
- Fix recovery scheduler stale-acknowledgement feedback loop (`src/core/recovery.rs`)
  by restarting `dirty_since` at the acknowledged snapshot's start time instead
  of keeping an expired deadline, preventing back-to-back recovery writes when
  write time overlaps typing while preserving the `15s + write_time` RPO.
- Skip rather than abort on the 128 MiB startup recovery byte budget
  (`src/core/recovery_store.rs`) so smaller recovery records sorted behind
  large ones are still offered at startup.
- Replace whole-document length-gated dirty hashing with exact `O(touched span)`
  copy-on-write baseline comparison (`SavedBaseline` in `src/core/document.rs`),
  reducing same-length edit dirty checks on 50 MiB documents from ~56 ms to
  microseconds (#124).
- Short-circuit tied line-ending tie-breaking (`src/core/line_endings.rs`) at
  the first leading convention instead of rescanning the entire document on
  tied mixed-EOL edits (#124).
- Add exact `O(|removed| + |inserted|)` incremental word counting
  (`count_words_after_edit` and `WordCountTracker::apply_transaction` in
  `src/core/word_count.rs`) wired into GUI and TUI edits so large-document
  edits update status-bar word counts instantaneously without a 200 ms rescan
  (#125).
- Plan sparse `Replace All` operations as per-match edits in a single
  `EditTransaction` (`LiteralSearch::replace_all_plan` in `src/core/search.rs`,
  wired into `src/app.rs`) so undo retains only matched and replacement bytes
  instead of a bounding span across unchanged text, and clarify simple
  case-folding and raw-UTF-8 matching semantics in `MatchCase` docs (#124, #125).
- Add exact one-sided Clopper-Pearson tail certification and binomial gate
  sample-size helpers (`clopper_pearson_upper`, `binomial_gate_sample_size`,
  `evaluate_latency_gate`) to `scripts/run_m1_baseline.py` (#124).
- Eliminate per-frame `rope.to_string()` copies in the TUI (`src/tui/mod.rs`)
  with a rope-native `LineTable::from_rope` cached per `(document_serial, revision)`
  and slice-only rendering of visible rows (#123).
- Extend `src/core/word_count.rs` CJK ideograph ranges with Unicode 15.1
  Extension I, Unicode 17.0 Extension J, U+3005, and U+3007.
- Expand `ThemePalette::validate` (`src/theme.rs`) to enforce contrast on drawn
  panel/window/selection/outline pairs (`text` on `surface`/`window`, `muted`
  on `surface`/`window`/`raised`, `accent` on `surface`, `outline` on
  `window`/`raised`, `text` on `selection`), fix integer modulo before `as f32`
  in `src/idle_screen.rs` so digital-rain columns vary across 36 distinct
  speeds instead of 3, and clarify `n = 30` order-statistic caveats and Windows
  build confounding in `docs/M5_EDITOR_EVIDENCE.md`.

## 0.1.0-beta.2.3 - 2026-12-07

- Record the 2026-12-07 Windows M5 CPU baseline receipt on `eframe` 0.38.0 and
  Rust 1.100.1 (`docs/evidence/m5-cpu-windows-2026-12-07.json`, `c34b735`),
  measuring 26% to 32% faster edit p95 latency while confirming 139,273
  whole-document AccessKit nodes remain the architectural bottleneck (#51).
- Identify candidate `0.1.0-beta.2.3` with Windows MSI package sequence `0.0.7`
  (upgrade code `04EFB570-9D04-49E1-B908-F5CEBD979E1B` unchanged).

- Add explicit, user-initiated GitHub release updates (`Help > Check for
  Updates...`, `noter update --check`, and `noter update --install`) using
  native HTTPS `curl` and `tar` with zero network client crates, pure-Rust
  SHA-256 verification before extraction, staged `--version` verification,
  dirty-document blocking, package-manager deferral, and zero background checks
  or log files (#115).
- Overhaul window themes: make Dark the clean-config default while preserving
  existing `theme = "system"` preferences; add paired Dark and Light slots with
  Appearance (`System`, `Dark`, `Light`) and Linux `Follow Omarchy`; unify all
  built-in palettes into one `ThemePalette` shape and fail-closed validator
  with accent hue checks and zero color literals outside palette values; load
  declarative `<config dir>/noter/themes/<slug>.toml` user themes (16 KiB cap,
  `schema = 1`, strict `#rrggbb`, unknown keys refused, live rescan without
  restart); add hover/focus preview cards and "Open themes folder" in the Theme
  menu plus `noter theme list` and `noter theme check FILE` (#78, #83).
- Scope the eight-copy retained `.noter-save-*.tmp` limit per destination file
  by tagging each sibling with a short BLAKE3 hash of the destination filename
  while still counting legacy untagged siblings conservatively, so one note's
  retained copies no longer block saving other notes in the same folder (#107).
- Add an actionable next step to the missing-file CLI error in both window and
  terminal launches while preserving Noter's strict no-auto-create contract and
  one-line file-error format (#108).
- Implement timed console input waiting on Windows (`WaitForSingleObject` plus
  `PeekConsoleInputW` / `ReadConsoleInputW` draining non-VT records) so split
  terminal Escape sequences wait up to 100 ms on Windows just as on Unix (#104).
- Show shared Unicode word counts (`N words`, and `N of M words` with a
  selection) in both the window and terminal status bars, counting alphanumeric
  runs and individual CJK ideographs on the source text, deferring scans above
  64 KiB until typing pauses for 200 ms, and dropping word count first in
  narrow terminal layouts (#111).
- Refresh `README.md` with clear Notepad-replacement positioning for plain text
  and Markdown, replace the stale terminal CRT-theme claim with host terminal
  colors and `NO_COLOR`, remove unmeasured speed claims, and move open
  data-affecting defects into a dedicated Known issues section (#110).
- Upgrade `eframe` to 0.38.0, `skrifa` to 0.50.0, and `rfd` to 0.18.0; adapt
  screenshot capture, theme code-block visuals, Markdown focus preservation,
  headless test frame cleanup, and font-fallback expectations for egui 0.38
  removing bundled monochrome emoji fonts; and refresh `THIRD-PARTY-LICENSES.html`
  and the README screenshots (#113).
- Adopt the shared `agent-baseline v1` working agreement in `AGENTS.md` with
  `CLAUDE.md` pointing directly to it (#117).
- Pin Rust 1.100.1 solely in `rust-toolchain.toml` and read it dynamically in
  CI workflows; remove redundant `package.homepage` and `rust-version`
  duplication; add daily grouped Dependabot updates, a Dependabot auto-merge
  workflow, and version comments on SHA-pinned actions; and remove
  `cancel-in-progress: true` from CI and security-audit workflows (#116).
- Collect Linux coverage once with `cargo llvm-cov --no-report` and enforce
  both the 80 percent workspace gate (with `lcov.info`) and the 90 percent
  trust-kernel gate via independent `cargo llvm-cov report --locked -p noter -p noter-platform`
  passes (#114).
- Upgrade `url` to 2.5.9 (RUSTSEC-2026-0592), `rustix` to 1.1.6
  (RUSTSEC-2026-0486), `pin-project-lite` to 0.2.19 (replacing yanked 0.2.17),
  and `form_urlencoded` to 1.2.3, and refresh `THIRD-PARTY-LICENSES.html`.
- Prevent `u16` overflow and tiny-terminal legend dispatch on SGR mouse press
  events, and drop orphaned CSI parameter bytes when a sequence is interrupted
  instead of inserting them as text.
- Persist clean externally diverged documents in terminal crash recovery on
  unexpected exit (`persist_before_exit`), render active feedback messages in
  the `^R` save-warnings footer, clear stale retained-sibling paths on new save
  errors, and keep refusal status text when clipboard paste is rejected.
- Drop CJK seconds units (`秒`, `초`) when shortening POSIX `T_FMT` strings for
  save receipts, and pass GUI save-receipt text to `FontFallback` so non-Latin
  locale clocks render without missing-glyph boxes.
- On Unix, wait up to 100 ms before interpreting a lone terminal ESC as
  Escape, so arrow, mouse, and paste sequences split immediately after ESC
  can finish without inserting their suffix as text. Windows retains the
  existing immediate-Escape behavior until its console adapter supports timed
  reads; #104 is only partially addressed.
- Clarify save refusal at the retained-sibling bound and terminal guidance on
  Unix. When in-place saves pause after eight retained `.noter-save-*.tmp` siblings,
  the status names the folder and explains that earlier versions were kept and to
  check and delete unneeded ones or use Save As. On Unix, the terminal review
  pane does not offer automatic removal that cannot succeed; it lists retained
  siblings and directs the user to check and delete them by hand. Ctrl+R opens
  save warnings and lists retained siblings even when no save succeeded in the
  current session (#59).
- Pin Rust 1.99.1 in the repository toolchain, both package manifests, and CI.
  Release Linux binaries stay on Ubuntu 22.04, so the published glibc floor
  remains 2.35 (#77).
- After a save that synced both the file and its folder and has no storage
  warning, the window shows `Saved N B, synced to disk` and the locale short
  time for three seconds, then `Saved`. Opening a file, reloading, or
  starting a new document clears it. A clock reading that contains a
  terminal control is not shown. Light and Dark use a green checked
  against the panel. Green Screen and Amber Screen use their existing
  phosphor text color, and those palettes are unchanged. The terminal shows
  the same sentence in green, or without color when `NO_COLOR` is set, and
  then returns to the position line. Windows has no directory sync, so a
  normal Windows save does not say `synced to disk`: the window stays
  `Saved` and the terminal stays `Wrote N bytes`. Uncertain durability and
  follow-up messages are unchanged (#82).
- The terminal follows the host terminal's colors. Headings, Markdown markers,
  and the current mode are cyan. Line numbers and shortcut labels are dim.
  Find matches, the position line, prompts, and the shortcut bars are reverse
  video. A committed save is green, a durability or storage warning is yellow,
  and a failed save is red. Those save lines are not reverse video. A
  non-empty `NO_COLOR` turns those colors off and keeps bold, dim, italic, and
  reverse. `--theme` still selects the window theme. Ctrl+T no longer switches
  a terminal palette (#80).
- Show a long save or recovery warning in full. It wraps at word boundaries,
  and Dismiss stays in the window. A committed save that keeps a sibling says
  the save happened and names the follow-up. When recovery is off, the reason
  and the next step stay visible for the session. Escape hides that terminal
  hint, and Ctrl+R shows the reason again. Saves still work (#68).
- When a path launch has a private recovery copy for that exact file, show a
  dismissible note that says to start Noter without a file. The note does not
  restore or delete the copy. Offer labels name the parent folder and the
  recorded time. Restore reattaches an existing regular file and stays dirty,
  so Save writes the recovered text back only while that disk revision is
  still current. A missing path, a directory, a symbolic link, or a path that
  cannot be checked stays untitled and says why, without quoting the path
  (#70).
- When a terminal save finds a disk change, offer reload, keep editing, Save
  As, and overwrite after a second confirmation. A metadata-only change says
  the text still matches. The open text stays recoverable until reload, a
  committed save, or an explicit discard (#71).
- Name the folder when a save cannot write, and say the open text was not
  written and the file on disk was not changed. The terminal also reports a
  private artifact that could not be removed (#75).
- Explain a missing or unreachable graphical display in one plain message,
  with `noter --tui`, instead of a toolkit error. `noter update` prints its
  local status whenever that window cannot open (#73).
- Restore the terminal when `SIGTERM` ends a terminal session. The alternate
  screen and mouse reporting turn off, and cooked settings return (#72).
- Fit the terminal shortcut bar and help overlay in an 80-column terminal.
  Labels stay whole, help names every binding and how to close it, and help
  rows stay inside the border (#89, #74).
- Upgrade `async-executor` to 1.14.1. Version 1.14.0 was yanked after a
  use-after-free when a waker fires during `Executor::drop`.
- Upgrade `pulldown-cmark` to 0.13.6 for RUSTSEC-2026-0433. Wikilinks stay
  disabled. Parsing without that option is outside the advisory, and the
  patched crate is what `cargo audit` accepts.
- Upgrade `pulldown-cmark` to 0.13.5 for RUSTSEC-2026-0414. Wikilinks stay
  disabled.
- Expand Windows mutation testing to sixteen complete partitions after
  partition 4 of twelve reached the 90-minute ceiling on main run
  41408493226. The mutant scope and the ceiling are unchanged.
- Expand Windows mutation testing to twelve complete partitions after a cold
  runner exceeded the unchanged 90-minute bound; retain the full mutation scope.

- Keep command-line usage errors to two lines with a help pointer, describe each
  public option in help, and omit help from file-open errors (#81).
- Document binary-installer extraction prerequisites, remove stale release
  examples, announce the Linux icon, and name retained private recovery records
  on uninstall (#76).
- Disclose the current window RTL caret and hit-testing defect alongside the
  accessible-text defect and extend the native verification case (#69).

- Add session start and cleanup protocol (`Start tidy, stop tidy`) to repository
  working agreement.
- Update `clipboard-win` to 5.4.3 and configure scoped cargo-audit policy for
  unmaintained transitive `zbus_names`, `zvariant`, and `zvariant_derive`
  advisories merged upstream into `zbus 6.0`.

## 0.1.0-beta.2.2 - 2026-10-13

Scoped follow-up to beta.2.1. This is not the beta.3 editor foundation, the
continuous Markdown workflow, or the release candidate. Issues
[#44](https://github.com/blisspixel/noter/issues/44),
[#50](https://github.com/blisspixel/noter/issues/50),
[#51](https://github.com/blisspixel/noter/issues/51),
[#52](https://github.com/blisspixel/noter/issues/52),
[#53](https://github.com/blisspixel/noter/issues/53),
[#54](https://github.com/blisspixel/noter/issues/54),
[#59](https://github.com/blisspixel/noter/issues/59), and
[#60](https://github.com/blisspixel/noter/issues/60) remain open.
The release tag is
[v0.1.0-beta.2.2](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.2),
published on 2026-10-13 from `e835efb9a7efd2f3d417d6e8558d90c59bed8259`.
[Publication evidence](docs/evidence/beta2.2-publication-2026-10-13.md) records
the public asset check.

- Refuse another save when a destination directory already holds eight retained
  `.noter-save-<hex>.tmp` siblings. The refusal leaves the open document
  unreplaced, does not delete those files, and leaves Save As available.
  A confirmed window or terminal action removes a sibling only after reopening
  it and checking that it is still the same single-link object. Unix keeps the
  file because it cannot delete that object by handle.
  [#59](https://github.com/blisspixel/noter/issues/59) stays open.
- Point cargo-wix at MSI package sequence 0.0.6 so this prerelease, whose
  identifier is not a single integer, can build the Windows installer.

## 0.1.0-beta.2.1 - 2026-10-12

Scoped follow-up to beta.2. This is not the beta.3 editor foundation, the
continuous Markdown workflow, or the release candidate. Issues
[#44](https://github.com/blisspixel/noter/issues/44),
[#50](https://github.com/blisspixel/noter/issues/50),
[#51](https://github.com/blisspixel/noter/issues/51),
[#52](https://github.com/blisspixel/noter/issues/52),
[#53](https://github.com/blisspixel/noter/issues/53),
[#54](https://github.com/blisspixel/noter/issues/54),
[#59](https://github.com/blisspixel/noter/issues/59), and
[#60](https://github.com/blisspixel/noter/issues/60) remain open.
The release tag is
[v0.1.0-beta.2.1](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.1),
published on 2026-10-13 from `4753953bd1748089752b7a173230e4909a5a723c`.
[Publication evidence](docs/evidence/beta2.1-publication-2026-10-13.md) records
the public asset check.

- Point cargo-wix at MSI package sequence 0.0.5 so this prerelease, whose
  identifier is not a single integer, can build the Windows installer.
- Refuse Linux tmpfs, ramfs and hugetlbfs recovery roots before creating
  recovery entries; retain existing records and report recovery unavailable.
  A real tmpfs terminal session shows that refusal, still saves, and leaves
  existing recovery bytes unchanged.
- Preserve every byte when an invalid shaped-text cursor reaches word deletion,
  preventing the upstream previous-word overflow in bounded editor buffers.
- Extend native Linux recovery access-denial fixtures to explicit and inherited
  named-user ACL grants, with independently successful adverse preconditions.
- Expose the latest terminal save's exact cleanup and durability warnings in a
  scrollable Ctrl+R view, including retained sibling names and inspection advice.
- Preserve tab-expanded diagnostic text and make scrolling reverse immediately
  at the end of terminal warning and uncertain-save views.
- Add a reproducible CPU baseline of the real bounded Text Mode adapter, with
  raw edit and idle samples, accessibility updates, and exact-source checks.
- Add active accessible-text source-equality checks with bundled fonts; retain
  an identified local-font reproduction of the current RTL duplication defect.
- Add native Linux recovery privacy fixtures with distinct unprivileged
  identities, independently verified shared-directory preconditions, live-stage
  access denial, exact restart recovery, and retained CI evidence.
- Add eight native Windows process-interruption recovery fixtures covering
  replacement and first-record directory barriers, exact restart candidates,
  predecessor retention, lease release, and unrelated-file preservation.
- Add reproducible editor-gate stress inputs, frozen hashes, and regression
  checks; document the next recovery and editor evidence work for beta.3.
- Record beta.2 publication, downloaded artifact verification, and the remaining
  beta.3/RC evidence gates in the documentation.

## 0.1.0-beta.2 - 2026-10-11

Published [focused hardening prerelease](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2)
from commit `9cdaa3b8cef9a85259236302654cbf40c34e7339`.
The [publication record](docs/evidence/beta2-publication-2026-10-11.md) records
passing PR/main CI, packages, checksums, SBOMs, provenance, and isolated Windows
installation. [Release readiness](docs/RELEASE_READINESS.md) retains the scoped
native limits and later checkpoint gates.

The native Omarchy retest is deferred. The hidden-workspace change remains an
unverified mitigation, with issue #44 open for follow-up evidence.

### Security

- Bind Windows recovery directory traversal and private child creation to the
  held parent handle, so a drive-letter remap cannot redirect a child open or
  create an empty recovery directory under a different pathname.
- Keep Windows startup recovery review moving when a private records folder
  contains an entry with an ambiguous Windows name. Retain and report the
  unsafe entry without exposing its spelling, while still offering valid
  recovery snapshots.
- Classify every opened Windows recovery directory's backing volume from its
  handle and refuse remote, removable, portable, read-only, WebDAV, CSV,
  virtual, or non-disk devices before recovery writes. This limits a
  drive-letter mapping race left by the earlier path-based fixed-drive check.
- Store new Windows recovery copies under the user's LocalAppData known folder
  while keeping preferences in RoamingAppData. Startup still reviews existing
  Roaming recovery records; Restore first persists a successor locally, and
  Discard deletes only the claimed old record. If an interrupted transfer
  leaves a schema-v2 predecessor and successor, restoring the local copy offers
  explicit cleanup of its older Roaming predecessor. A successful retry clears
  that copy's cleanup warning without hiding another cleanup failure. Failed deletion
  retains the retry action, and only an exact schema-v2 successor relationship
  labels a Roaming record as its older copy. A linked schema-v1 or generation-gap
  Roaming record stays intact and gets a separate Restore / Later / Discard
  review after the restored local document is saved without a durability
  warning. Save and Exit pauses for that review in the same GUI or terminal
  session.
  A Save with a durability warning keeps the document in the editor,
  retains or creates its private recovery copy, and asks for another Save.
- Replace existing Windows recovery records through held stage and predecessor
  handles. Preserve a private backup across the first directory sync, install
  the new record exclusively, and retain available snapshots for startup
  review when a barrier or competing name stops the operation.
- Replace deprecated Unicode formatting controls with visible placeholders in
  terminal document views and diagnostic paths.
- Reserve the Unix binary install stage inside a private directory and reject
  install paths another user could replace during the copy and version check.
  Inspect long-format macOS directory permissions so ACL grants cannot be
  hidden from that check. On Linux, reject access using the ACL mask reflected
  in the group mode bits.
- Escape terminal control and text-reordering characters in startup file-load
  errors, preventing a crafted filename from changing terminal state.

- Refuse registered Windows Cloud Files sync roots at the state path or any
  bound recovery directory before writing recovery bytes. A missing or failed
  classification API also refuses recovery rather than treating an unknown
  root as local.
- Inspect Windows recovery replacement stages, destinations, and backups
  through the held records directory. Reconciliation holds the exact opened
  destination while checking it, deletes only opened stage or backup files, and
  installs an opened stage through that directory after a partial replacement.
- Enumerate Windows recovery entries through the held directory handle, with
  the existing startup and cleanup entry limits. A parent path change cannot
  redirect the scan to another directory.
- Install new Windows recovery records from the opened stage relative to the
  held records directory. A stage pathname swap cannot redirect the installed
  bytes; an existing destination remains exclusive and follows the replacement
  reconciliation path.
- Classify Windows recovery entries through the held directory. Startup
  inspection skips directories and final reparse points without following a
  raced parent pathname.
- Create staged Windows recovery snapshots relative to the held records
  directory. An outside destination or invalid entry name is refused without
  creating a stage or parent directory. Stage observation and existing-record
  replacement were completed in later M4-H1 work.
- Delete Windows recovery entries through their opened handles. If a checked
  entry name is replaced before cleanup, the replacement is preserved.
- Open routine Windows crash-recovery entries and create lease or quarantine
  entries relative to the held records and quarantine directories. A final
  link is refused, private creation stays exclusive, and an opened file retains
  its identity across a name change. Stage observation, existing-record
  replacement, reconciliation, and synchronization remain in
  M4-H1 work.
- Bind crash recovery to verified, held directories on Linux and macOS. Noter
  reopens the state directory from `/` without following links and refuses it
  when another user could change a directory on the way, when the state
  directory is not yours, when a recovery directory is a link, or when it is on
  a known network or shared-folder file system. Noter's state and recovery
  directories are made private. On macOS their access control lists are
  removed, and an ancestor with an ACL grant is refused while deny-only ACLs
  remain accepted. A group-writable ancestor requires the sticky bit, even
  when its group number matches the user's. Every record, lease, and
  quarantine operation runs through the held directories, so renaming a parent
  directory cannot redirect recovery content, and a recovery
  tree removed while Noter runs fails persistence visibly instead of losing
  snapshots. When recovery is refused, the message names the directory and the
  reason. On Windows, recovery file operations refuse paths outside the held
  directories.

### Changed

- Make each keystroke in the window cost the document core about a thirtieth
  of what it did on large files. The edited text is compared with the document
  chunk by chunk instead of being copied and compared character by character,
  line endings are recounted only around the edit, and the document is hashed
  for its unsaved state only when its length matches the saved length. The
  median core cost at 8 MiB fell from about 30 ms to 1.0 ms
  (`cargo bench --bench edit_latency`).

### Added

- Adapt to the Linux desktop session under the System theme. Noter reads the
  active Omarchy palette (`colors.toml`), validates its colors against WCAG
  contrast rules, and checks for updates every 15 seconds or when the window
  regains focus. It also tracks the desktop text scaling factor
  (`org.gnome.desktop.interface text-scaling-factor`) via gsettings.
- Install a Linux desktop entry (`noter.desktop`) and SVG icon (`noter.svg`)
  into `$XDG_DATA_HOME` via `scripts/install.sh`, with `StartupWMClass=noter`
  matching the window's application ID. Uninstalling removes both files when
  they belong to that install.
- Set Linux Wayland and X11 application ID to `noter`.
- Draw text in any script the computer has a font for in the window.
  Chinese, Japanese, Korean, Arabic, Hebrew, Indic, Thai, and other text drew
  as replacement boxes because the bundled fonts cover only Latin, Greek,
  Cyrillic, and emoji. When a document or an edit contains characters those
  fonts lack, Noter now reads the system's local font directories on a
  background thread and adds the fonts that cover them as fallbacks. Typed,
  pasted, and input-method text and the file name are covered the same way.
  Nothing is downloaded, no font is read until text needs one, and loaded
  fonts are capped at 192 MiB. Each font run is shaped, but a line that mixes
  left-to-right and right-to-left text is not yet ordered by the Unicode
  bidirectional algorithm; the terminal interface uses the terminal's own
  layout.

### Fixed

- Keep release artifact validation and versioned installation instructions
  aligned with the Cargo package version; reject drift in configuration checks.

- Pass the selected file through Linux Open With, apply both desktop-entry
  escaping layers to executable paths, and preserve another install root's
  launcher and icon during uninstall. Native GIO launch regressions cover
  multibyte names, spaces, percent signs, backslashes, quotes, and shell symbols.
- Correct prerelease notes that called beta builds alpha and deferred native
  checks to an already published checkpoint. Report current release limitations
  and link the version-matched readiness record.
- Disable vertical sync under Wayland display sessions and suppress periodic
  background file inspection when the window is hidden or occluded to mitigate
  compositor stalls on inactive workspaces. Native Hyprland verification remains
  pending.
- Enforce a minimum separation gap between menu item labels and their shortcut
  text across application menus and the Markdown formatting popup, preventing
  long labels from running directly into right-aligned shortcuts.
- Render strong emphasis using high-intensity contrast in the Green Screen and
  Amber Screen CRT themes, ensuring bold text remains distinctly visible in
  monospace themes that lack heavy typographic weights.
- Clarify source install destinations in README and installation guides,
  identifying Cargo's binary directory as the default target and documenting
  Linux desktop launcher and icon placement.
- Preflight Linux file dialog requests to avoid freezing the window when a
  portal backend is missing or hung (such as in Hyprland without
  `xdg-desktop-portal-gtk` or `zenity`). Noter checks the portal bus first and
  shows clear guidance in the window instead of blocking the UI thread.
- Move backward by characters from the caret without rescanning the document
  prefix on every step.
- Move backward by words without allocating a position for every preceding
  character. This removes a large transient allocation from word navigation
  near the end of a large document.
- Verify source-built executables before replacing a working install on
  Windows, macOS, and Linux; failed source builds keep the previous binary.
- Restore a retained Windows binary before retrying an install interrupted after
  the previous executable was moved aside. A failed retry keeps that executable,
  while uninstall removes it.
- Reject a rebound Windows recovery stage before replacing an existing record,
  even when the replacement has identical bytes. The intended snapshot is
  bound to the opened stage before its handle closes.
- Flush the retained Windows records directory after a recovery record commit.
  A directory-barrier failure now reports a persistence warning while keeping
  the committed record available for later recovery. Quarantine copy and
  source-cleanup barriers now flush their held directories too. A failed
  quarantine barrier retains one bounded copy for review instead of creating
  another copy on every retry.
- Pause every terminal Save and Save As after an uncertain commit. `^R` now
  shows a bounded record for each unresolved destination, its recovery detail,
  an explicit exact path-copy action, and a per-record reconciliation decision.
  Saving and exit resume only after the user has inspected and reconciled all
  records; reconciliation does not write or retry.
- Explain a missing Linux window library instead of crashing. Without
  `libxkbcommon-x11` the window aborted with a panic. Noter now checks the
  keyboard, display-protocol, and OpenGL libraries the window loads for the
  X11 or Wayland session it will use, names
  any that are missing with the Debian, Fedora, and Arch packages that
  provide them, suggests `noter --tui`, and exits with status 1. The packages
  are listed in the installation guide.
- Open the window on macOS. The terminal fallback treated every Unix system
  without `DISPLAY` as headless, so macOS launches opened the terminal
  interface or failed without a terminal. The fallback now applies only on
  Linux and the BSDs, and only when standard input and output are interactive
  terminals. `--gui` forces the window, and `noter update` prints its status
  when no window can open.
- Keep unsaved text in the terminal interface when saving fails. Answering yes
  to the exit prompt used to exit even when the save hit a conflict, failed,
  had an uncertain outcome, or the document was untitled. Exit now waits for a
  committed write, and an untitled document asks for a name first.
- Add Save As for named documents in the terminal interface (^O, prefilled with
  the current name) so a document whose file changed on disk can still be
  saved elsewhere. ^S saves in place. Save As asks before replacing an existing
  file, a save that would split a hard link asks first, and after an uncertain
  save outcome, saves to that file pause while other destinations stay
  available.
- Place the terminal caret, mouse clicks, and search results on character
  boundaries. A click inside multibyte or wide text, or a search near
  characters whose case folding changes length such as the Kelvin sign, could
  previously land inside a character and stop the editor. Search now uses the
  same Unicode case folding as the window, repeats advance to the next match,
  and the status names the match number.
- Scroll long lines horizontally in the terminal interface instead of wrapping
  them across the layout, measure columns in terminal cells so wide characters
  and tabs align, keep the view where the mouse wheel moved it until the next
  key, and style Markdown without moving any character.
- Decode terminal input across read boundaries. A character, key sequence,
  or mouse report split between two reads used to turn into garbled text or
  the wrong key. Unbound control keys no longer insert control characters,
  Ctrl+J reaches Go To Line, and a bracketed paste arrives as one undoable
  edit with the document's line endings, so a pasted Ctrl+O or Ctrl+S byte is
  text instead of a command.
- Restore the terminal after a panic in the terminal interface. Release
  builds abort on panic, which skipped the code that leaves raw mode, so the
  shell was left without echo. A load failure also no longer leaves the
  alternate screen on, a resized terminal is redrawn without a keypress, and
  a hung-up terminal ends the session.
- Keep unsaved terminal text through a crash or a lost terminal. The terminal
  interface now shares the window's private crash recovery: dirty text is
  written after a short idle pause, on macOS, Linux, and the BSDs a closed
  terminal or dropped SSH session writes it before exit, and the next
  untitled launch offers Restore, Discard, or Later. It also shares the
  window's bounded Undo, which groups typing into steps the same way.
  Applying an edit no longer copies and compares the whole document; drawing
  the screen still reads it, which remains open performance work.

- Make the installer scripts work. The documented one-line commands pointed
  at `releases/latest/download/install.sh` and `install.ps1`, which were
  never published, and GitHub's `latest` skips prereleases, so both failed.
  The README and installation guide now download the script from the
  repository to read before running. The scripts find the newest release
  including prereleases, verify the checksum, check the binary's version,
  install by renaming a staged copy, and gain `--uninstall`. A checkout again
  builds from source by default, as documented, with `--binary` to download
  instead. The PowerShell script keeps `%VARIABLE%` entries in the user
  `PATH` unexpanded, no longer closes the calling session, replaces a running
  `noter.exe`, and verifies checksums under PowerShell 7 as well as 5.1.
  Both scripts run entirely from a function, so a partial download executes
  nothing.

### Security

- Restore mutation testing for terminal text safety. A broad `[Tt]erminal`
  exclusion added in beta.1 removed every mutant whose name or path mentioned
  a terminal, including all of the new terminal-safe drawing module. The
  exclusion now names only the interactive terminal primitives that need a
  real terminal.
- Draw document text, file names, typed input, and messages in the terminal
  interface through one terminal-safe path. Control characters, including
  escape sequences that could set the window title or write the clipboard
  through OSC 52, C1 controls, and bidirectional overrides, now appear as a
  visible replacement character instead of reaching the terminal.

## 0.1.0-beta.1 - 2026-09-25

This terminal preview lacked crash recovery and had save-failure and
terminal-control defects corrected by beta.2. Its documented installer commands
also required later fixes.

### Added

- Add native Terminal User Interface (TUI) mode (`noter --tui [file]`) using
  core document and revision operations, featuring
  dual Nano and modern keyboard shortcuts, mouse navigation, full 5-theme
  palettes, formatted Markdown preview, and automated headless fallback.
- Add safe terminal raw mode and geometry primitives to `crates/noter-platform`
  supporting Windows ConPTY and Unix termios.
- Add standalone binary installer scripts (`scripts/install.sh` for macOS and
  Linux, `scripts/install.ps1` for Windows) supporting verified precompiled
  release downloads with SHA-256 checksum validation and source build fallback.
- Support fluid Markdown inline style continuation across Enter line breaks via
  pending inline run reopening, preserving formatting without emitting empty
  syntax pairs to disk.

### Changed

- Set theme-specific text caret colors and stroke widths across all themes,
  ensuring Green Screen and Amber Screen specialty themes display phosphor-green
  and phosphor-amber cursors instead of light blue.
- Eliminate one-frame status bar render latency during caret navigation and
  remove redundant repaint requests on selection updates.
- Add the first Windows M4-H1 recovery namespace foundation. Production
  recovery now validates an absolute fixed-drive NTFS state path, rejects
  reparse and cross-volume directory components, verifies stable preferred
  directory identities, retains the complete ancestor and recovery handle
  chain without delete sharing, and hardens the owned recovery directories to
  a protected inheritable user-and-SYSTEM DACL before writing recovery bytes.
  Record operations remain pathname-based, so M4-H1 is still in progress.
- Correct the post-alpha roadmap sequence so recovery namespace binding remains
  the explicit safety prerequisite before the beta editor feasibility gate, and
  update installation and playtest guidance for the published alpha.2 release.

## 0.1.0-alpha.2 - 2026-08-29

### Added

- Add a [playtest brief](docs/PLAYTEST.md) that records what changed for the
  current round, which findings were fixed or declined, what is deliberately
  still open, and which product surfaces remain unexercised.
- Fail closed on a startup document argument that cannot be opened: a missing
  path, a directory, or an unreadable file now prints one line to standard error
  and exits 2 instead of opening a window that looks like a new blank document.
  Content problems such as invalid UTF-8 still open the window and report there,
  because those also arrive from the Open dialog and desktop file associations.
- Name the window `Update status - Noter` while the status opened by
  `noter update` is showing, so that session is distinguishable from a blank
  editor without reading the window contents.
- Answer `noter update --help` with the usage block instead of an error, and
  state the FILE and local-only update contract in that block.
- Add `RecoveryScheduleState::next_persist_delay`, the pure wake-up deadline an
  interface needs to keep the recovery-point objective while it sleeps.
- Record the `0.1.0-alpha.2` correctness matrix, mapping dogfood-critical
  recovery, conflict, clipboard, navigation, coverage, security review, and
  live native recovery evidence to the scoped prerelease decision.
- Record partial M2 installed-product evidence for a disposable Windows
  PowerShell source install at commit `91ed8d7` with exact-head main CI.
- Route Markdown active-block word, Home/End, and document keyboard gestures
  through the same pure caret path as Text Mode.
- Route Text Mode word, Home/End, and document keyboard gestures through pure
  caret navigation with Windows-like Ctrl and macOS Option/Cmd policies, leaving
  plain arrows to egui.
- Add pure UTF-8 caret navigation for character, classic word token, logical
  line step, line home/end, and document endpoints, plus a long-session undo
  history fixture that proves retained history never exceeds configured ceilings.
- Wire owner-restricted crash recovery into the application: dirty-session
  persist under the platform-selected per-user state directory, startup Restore
  / Discard, quarantine notices, Save and Discard cleanup, and a visible recovery
  persist-failure notice.
- Add external-change Overwrite Disk Version behind an explicit second
  confirmation; Keep Editing still never rebaselines the trusted disk version.
- Add Edit menu Cut / Copy / Paste on the shared edit-command path with platform
  shortcuts and `EditOrigin::Paste` / programmatic cut intent.
- Add View menu Full Screen toggle with the F11 shortcut.
- Add Markdown Mode strikethrough formatting on the formatting bar.
- Add pure M4 crash-recovery scheduling, versioned record integrity, and startup
  disposition logic with 2-second idle and 15-second max dirty persistence
  policy, epoch-correlated persist acknowledgements, checksum validation, UTF-8
  character-boundary selection checks, and quarantine reasons that never write a
  user document path.
- Add durable owner-restricted recovery storage that stages protected siblings,
  installs or replaces instance records atomically, cleans exact displaced
  artifacts where supported or retains bounded recovery slots, bounds startup
  review by entry and aggregate byte budgets, offers at most 32 restores per
  launch, and reports quarantine relocation failures instead of claiming
  success.
- Document that alpha.2 recovery supports only normally permissioned, local,
  owner-controlled per-user state roots. Group-writable or ACL-shared
  directories and redirected, synchronized, network, removable, or
  weak-filesystem state roots remain outside this prerelease boundary.

### Fixed

- Read the release draft back out of the release list instead of by tag. A
  draft is not addressable by its tag: GitHub associates a release with its tag
  only at publication, so `GET /releases/tags/{tag}` answers 404 for every
  draft. Three publication steps used that endpoint while the release was still
  a draft, including the retry path meant to recover a previous attempt, so the
  first run that got as far as uploading assets could neither verify nor retry
  them. Each draft-stage readback now filters the release list by exact tag and
  fails closed unless exactly one release matches. Every existing check is
  retained: the draft must still be a private prerelease at the expected tag,
  and every asset's name, upload state, size, and server-side SHA-256 must still
  match the local payload before attestation and publication.
- Validate the four target-specific SBOMs as global release artifacts. They are
  named for a target but are not built by one: `dist` models `extra-artifacts`
  as a single global step, and `scripts/generate_release_sboms.py` emits all
  four in one invocation on the global runner, which is the only job that
  installs cargo-cyclonedx. The release artifact validator required each one
  from its own target's build container, so the first publication attempt
  failed while assembling local artifacts, before any release existed. No
  publication path is weakened: the SBOMs are still required, still bound to the
  reviewed 20-file inventory, and now checked against the container that
  actually produces them.
- Stop counting the whole document before every insertion. Both bounded text
  buffers computed a character clamp from a full character count, but the
  document editor sets no character limit, so that scan ran on every keystroke,
  tab, newline, and input-method commit to derive a bound that could never
  apply. The count now runs only when a limit is set, matching the guard egui's
  own buffer uses. The bounded find and replacement fields do set a limit, so
  their clamping is unchanged.
- Print command-line output from Windows release builds. Release builds link
  against the graphical subsystem so opening a document never flashes a console
  window, but a process started from a shell then inherits no console at all,
  so `noter --version`, `noter --help`, an unknown option, and an unopenable
  startup path all set their exit code while printing nothing. The launching
  shell's console is now bound before the message is written. A stream the
  shell already redirected keeps its own handle, so `noter --version > file` is
  unchanged, and a graphical launch attaches nothing. Only the four paths that
  exit immediately attach a console; a session that goes on to open a window
  never ties its lifetime to one. Recorded in
  [M2_INSTALLED_EVIDENCE.md](docs/M2_INSTALLED_EVIDENCE.md) against a release
  binary, with a control run of the previous build that printed nothing.
- Validate Unix and macOS recovery lease identity and hard-link count before
  pathname cleanup and ratify the original object's link count afterward. A
  detected replacement or added hard link fails cleanup. These checks report a
  detected rebind but do not make pathname unlink atomic against a writer
  controlling the recovery directory or undo a wrong unlink.
- Preserve LF, CRLF, CR, and mixed source exactly through Text Mode plus active
  editing and inactive rendering in Markdown Mode. Logical newlines render,
  select, and delete atomically; Text Mode and active Markdown source editors
  copy and cut exact native source. Enter, paste, and IME input follow the
  nearest whole-document convention within the exact source-byte ceiling.
- Keep the exact Unix parent directory opened for atomic replacement or
  exclusive installation in a one-shot commit receipt. General-save durability
  and cleanup use that held directory instead of reopening a pathname that may
  have been renamed or rebound. Recovery creates its single keyed stage through
  the same held parent and consumes that stage with a descriptor-relative rename,
  so a successful in-boundary commit leaves no recovery sibling to clean.
  Postcondition checks reject false success if the destination no longer names
  the stage, but cannot preserve a predecessor already replaced by a writer
  controlling the directory. Windows retains its explicit file-only durability
  result.
- Reconcile every Windows replacement result against the intended recovery
  bytes and captured predecessor before cleanup. Proven commits remove only
  the exact verification handles, using immediate unlink semantics when the
  filesystem supports them; ambiguous outcomes fail closed and preserve the
  staged content and predecessor needed for recovery. Deterministic per-instance
  stage and backup slots make later retries return `ResourceBusy` before they
  can accumulate another pair of artifacts.
- Ignore only a recovery candidate that disappears between startup enumeration
  and metadata lookup. Preserve and surface every other metadata I/O error so
  an inaccessible recovery record cannot be silently omitted from a successful
  scan.
- Make quarantine durability explicit: sync the verified quarantine file and
  its parent before deleting the validated source under the platform cleanup
  contract, then sync the source parent. Failures retain the original or report
  the durable quarantine copy instead of claiming cleanup that may not survive a
  crash.
- Retry a failed dirty recovery persist after a bounded one-second backoff while
  retaining the newest revision and epoch. Clock regression reanchors that
  backoff without creating a zero-delay repaint loop.
- Bind external-change overwrite confirmation to the exact regular-file
  observation reviewed. If the disk entry changes before the second
  confirmation, Noter preserves the newer revision and opens a fresh conflict
  decision instead of silently rebaselining and overwriting it.
- Let keyboard and screen-reader users activate inactive formatted Markdown
  with Enter, Space, or the platform accessibility Click action. Text Mode and
  active Markdown editing now expose stable, distinct accessible editor names.
- Reject repository documentation links through every symbolic path component,
  including links that resolve back inside the checkout, so validation behaves
  consistently across Git hosts and cannot approve a repository escape.
- Serialize publication attempts for the same release tag without canceling or
  replacing a queued run. Pull-request plans and dry runs retain isolated
  concurrency groups.

- Open private recovery storage only once during application construction, and
  isolate application unit tests from the platform recovery directory so
  parallel test leases cannot race or inspect a developer's recovery state.
- Retain a recovery artifact whose canonical or keyed pathname names a different
  instance than its encoded header. Once neither identity is live, startup
  reports the exact mismatch without offering or moving the record, and public
  quarantine refuses to move it without a single unambiguous dead-instance
  claim.
- Replace mutation-sensitive recovery verification and coalescing index loops
  with structurally finite traversal. Partition the expanded Linux and Windows
  mutation scopes behind one fail-closed aggregate check so every candidate
  remains required without exceeding the per-job execution ceiling.
- Fence recovery persistence before Save deletes a clean record or Discard,
  Restore, New, or Open retires an instance. Delete both independently locked
  lease paths through their open handles on Windows. Unix validates identity
  before pathname unlink and ratifies link count afterward. A detected rebound
  fails cleanup, but alpha.2 does not claim atomic unlink against a writer
  controlling the recovery directory.
- Treat ignored recovery backup cleanup or parent-directory sync as a failed
  successor transfer, so Restore retains its predecessor until the new record
  is durably established. Schema v1 metadata can no longer suppress a genuine
  schema v2 record with forged revision fields.
- Bind Keep Editing to the exact successfully inspected disk state. A later
  revision with the same broad conflict category prompts again, and an
  uninspectable state is never permanently acknowledged. Text, paste, and IME
  input from the frame that opens the prompt resumes after the decision.
- Preserve canonical Markdown selection when Enter cancels an unfinished IME
  pre-edit, leave list markers and emphasis-like text inside code blocks
  literal, and ignore keyboard auto-repeat for formatting toggles.
- Keep CJK IME pre-edit text in a transient widget draft in Text and Markdown
  modes. Composition remains visible but does not enter the document, dirty
  state, Undo history, or crash recovery until Commit; cancellation restores
  the authoritative text and selection. An active composition retains its
  final Commit when another control claims focus in the same frame.
- Discard deferred editor, Find, and Markdown input whenever New, Open, Reload,
  or Restore advances the document generation, so queued input cannot replay
  into replacement text. Recovery-unavailable guidance also preserves a more
  specific Open or Reload failure already shown to the user.
- Reschedule crash recovery after Undo and Redo, including dirty-to-dirty
  history transitions and cleanup when history returns to the saved baseline.
- Protect a clean in-memory revision immediately when its disk file changes.
  Native Close and destructive actions now treat it as unsaved, status and the
  title show Modified, recovery preserves it, and ordinary Save still fails
  closed against the external revision. Focus-regain inspection runs before
  same-frame file commands and invalidates any older close authorization.
- Keep startup recovery memory bounded by retaining metadata and exact open
  handles rather than document content. Reload and revalidate a selected record
  under an exclusive instance claim immediately before Restore or Discard, and
  surface incomplete bounded scans without touching unreviewed records.
- Add recovery schema v2 causal generations and whole-record integrity while
  preserving exact schema v1 reads. Coalesce only strict same-instance revision
  order and proven predecessor links; retain legacy, sibling, identity-conflict,
  and equal-revision divergent branches as separate offers without trusting wall
  clocks.
- Make recovery cleanup ownership-specific. Save removes only canonical and
  keyed temporary artifacts for its leased instance; Restore and Discard remove
  only artifacts authorized by revalidated handles under the platform cleanup
  contract and never sweep another live window's document lineage. Once Restore
  persists its successor, later cleanup failure leaves the successor durable,
  opens the recovered document, and surfaces a warning that later successful
  cleanup cannot erase. Successful external Reload also retires the explicitly
  discarded private copy, while failed Reload preserves it.
- Authorize damaged-record quarantine from the exact opened artifact and refuse
  relocation when validation detects that the pathname changed or its instance
  is live. Filter irrelevant and live artifacts before charging startup
  candidate budgets so bounded scans cannot deterministically starve a dead
  canonical record.
- Reject a startup argument naming a final symlink, Windows reparse point,
  directory, FIFO, or other special file through the same no-follow regular-file
  preflight as the loader. Content validation remains deferred to the GUI.
- Preserve Find and Go To Line focus across keyboard zoom and fullscreen
  commands. View-menu zoom actions are disabled at their limits, and Find Next
  or Find Previous with no query opens Find instead of doing nothing.
- Correct prerelease integrity guidance to distinguish archive and MSI
  checksum coverage from attestation-only assets, disclose MSI elevation and
  system PATH behavior, and put backup, signing, platform-evidence, changelog,
  and correctness-matrix guidance directly in the release notes. Require
  successful exact-main CI before creating the verified tag, create or safely
  refresh one private GitHub draft with the exact workflow artifacts, attest
  that payload, then apply reviewed notes and publish it. Release artifact
  downloads now retain their source containers so filename collisions fail
  closed. The workflow requires every local and global build, assembles exactly
  the reviewed cargo-dist plan inventory, binds target archives, checksums, and
  SBOMs to their producer, verifies every checksum sidecar and the unified
  checksum, and compares the private draft's uploaded names, sizes, states, and
  GitHub SHA-256 digests to the local attestation payload before attestation and
  again immediately before publication.
- Bound Markdown's automatic inline reopening and list, quote, and inline-run
  Enter transforms before they mutate the active draft. Input at the document
  ceiling is rejected or UTF-8-truncated without removing an existing suffix.
- Preserve repeated and interleaved Enter, text, paste, and IME events in
  Markdown Mode, keep following lines separate, and apply automatic list or
  quote continuation only when the caret is at or after the complete source
  marker. Pending inline-marker reopening also stops at the first earlier
  order-sensitive event.
- Keep custom word, line, and document navigation behind earlier text, paste,
  IME, pointer, and accessibility events from the same input frame in both
  editor modes.
- Keep Markdown formatting shortcuts behind earlier ordered editor input from
  the same frame instead of applying them before those bytes.
- Preserve Find and Replace input order around Enter so navigation and
  replacement use only text that arrived before the command.
- Serialize file, edit, view, navigation, formatting, Enter, and Find or Replace
  commands through one ordered input path. Repeated commands execute once per
  event, and text, paste, IME, wheel, pointer, touch, and accessibility input
  cannot be overtaken by a later shortcut from the same frame.
- Preserve deferred Markdown ownership across frames only while the active
  editor still owns the sequence. Pointer, touch, Tab, accessibility-focus, and
  window-focus changes release later input instead of routing it back into a
  control that lost focus.
- Give Go To Line exclusive ownership of every input event through Enter,
  Escape, button or window pointer release, touch completion, or accessibility
  Click. Only the ordered document-input suffix can resume after a successful
  navigation or dismissal, so line-field input cannot leak into the document
  and later text, paste, IME, or key input cannot be lost.
- Isolate destructive confirmation and recovery dialogs from editor input.
  Input that opened a blocking prompt is discarded behind it, and deferred
  editor input is held until an already-open prompt is resolved. Input after
  the event that actually dismisses the final modal resumes in order with
  document focus restored. File shortcuts also wait for an active IME commit
  before deciding which document generation they affect.
- Associate the visible Find, Replace, and Line number labels with their text
  inputs in the accessibility tree.
- Keep a window's recovery lease for its complete lifetime, including after
  Save, and remove only the recovery record when content becomes clean.
- Treat recovery lease acquisition and ownership-probe errors as unavailable
  recovery instead of exposing a potentially live record to another window.
- Keep recovery worker epochs monotonic across New, Open, Restore, and Discard,
  and ignore stale UI completions without deleting a newer record.
- Transfer Restore to a newly leased durable record before deleting the startup
  copy. Identity, lease, or write failure keeps the original offer and reports
  the unavailable recovery state instead of leaving restored text only in
  memory.
- Rearm dirty-document recovery when Open is cancelled or Open or Reload fails
  after an explicit Discard decision, so the document left on screen does not
  remain without a scheduled recovery record.
- Let the Windows benchmark harness briefly observe a process whose exit raced
  `TerminateProcess` or the Job Object identifier-list snapshot, avoiding a
  false cleanup failure after bounded-output termination while sharing the
  existing absolute process-tree deadline across every captured handle. Invalid
  or oversized process counts still fail closed.
- Close simple bold, italic, strikethrough, and inline-code runs before a line
  break at the end of the run in Markdown Mode. The same markers reopen only
  when the next character is typed, so the file never stores an empty pair such
  as `**\n**`.
- Focus the untitled editor on first launch so typing does not require a click.
- Report `Unsaved` for a never-saved document instead of labeling it `Saved`.
- Skip the startup recovery prompt on an explicit file open without deleting
  the private recovery records. Discard remains an explicit choice.
- Book a follow-up frame when only the caret moves so the status bar line and
  column catch up after an idle window.
- Persist crash-recovery records on a dedicated I/O thread so durable write and
  `fsync` do not stall typing. Completions stay epoch-tagged; a late write
  cannot revive a record after Save or Discard.
- Keep Editing no longer reopens the external-change prompt just because the
  local document revision moved. A different disk classification still prompts.
- Escape or Later on the startup recovery offer hides it without deleting the
  private copy. Restore no longer immediately replaces the recovered document
  with the next offer.
- Enter in a Markdown list item or quote continues the marker; Enter on an empty
  item exits to a paragraph.
- Alt+Z toggles Word Wrap in Text Mode. Ctrl+Shift+M (Command+Shift+M on macOS)
  switches Text and Markdown Mode. Both are ignored while Find or Go To Line
  owns the caret.
- Enter in the Replace field replaces a selected match, otherwise finds the next
  match. Opening Find with a selection no longer forces Replace All to Selection
  scope.
- A living Noter window holds an exclusive recovery lease so another window
  cannot Restore or Discard its in-flight private copy. A crash releases the
  lease so the next launch can offer restore.
- Update `webbrowser` to 1.2.4 for RUSTSEC-2026-0257, where Unix `BROWSER`
  handling allowed browser argument injection. The dependency reaches Noter
  through `eframe`, and only an explicitly clicked link uses it.
- An idle window no longer holds a CPU core. The window title was sent as a
  viewport command on every frame, and every viewport command requests a
  repaint, so the event loop never slept. The title is now sent only when it
  changes, and a dirty document books its own repaint from the recovery
  schedule so sleeping cannot lengthen the recovery-point objective. A local
  Windows release measurement fell from 100.2 percent of one core to 0.42
  percent over 15 idle seconds, with the working set down from 87.2 MiB to
  67.2 MiB.
- Recovery persist no longer leaves Unix-exchanged or hard-linked stage files
  after a successful commit.
- Recovery scan no longer treats a missing quarantine source as success or
  swallows quarantine I/O errors.
- Recovery scheduling no longer disables the recovery-point objective when the
  monotonic clock regresses, and no longer accepts late persist acks after Save
  or Discard.
- Mid-codepoint recovery selection offsets are rejected instead of offering a
  restore that would corrupt caret placement.
- Markdown strikethrough marker ambiguity handling shares the bold double-marker
  path without Clippy-identical arms; active-state checks avoid redundant
  selection clones.

### Changed

- Publish `v0.1.0-alpha.2` as the first Noter release. It is a prerelease for
  careful dogfood with backups, built from the exact protected-`main` tip after
  that commit passed hosted Windows, Linux, and macOS CI. Every asset carries
  GitHub build provenance; the artifacts are not Windows or macOS code-signed.
- Separate the Windows console-attachment decisions from the unsafe calls that
  produce them, so the policy is proved rather than asserted. The bound-handle
  predicate and the per-stream readiness decision are pure and covered
  exhaustively, including the refusal an unrecognized standard-stream
  identifier produces. `attach_parent_console` is one wrapper over a
  platform-selected implementation, matching the dispatch every other operation
  in `noter-platform` already uses, so its two same-named target variants no
  longer report each other as untested code. The remaining unsafe call sequence
  is excluded from mutation with its reason recorded: reaching it needs a
  process that owns no console, and exercising it rewrites process-global
  standard-handle slots that the parallel test harness is using.
- Widen the Windows mutation partition from six shards to eight. Windows is the
  slowest runner and its widest shard reached 80 of its 90 minutes, so further
  candidates cancelled it at the ceiling instead of reporting a result. The
  configured source and filter scope is unchanged; only the partition is wider.
- Specify the M5 production-editor gate as a one-week measured decision with a
  rope-authoritative semantic model, bounded visible layout, retained
  full-document accessibility, real screen-reader and CJK IME evidence, exact
  latency and memory budgets, and explicit go, conditional-go, and no-go rules.
- Keep the macOS mutation campaign on executable macOS and shared Unix code.
  Windows-only receipt and commit mutations remain owned by the sharded Windows
  campaign instead of appearing as equivalent macOS survivors.
- Prove both split-CRLF range endpoints and real recovery-lease identity and
  hard-link transitions directly. Explicit Unix and Windows recovery helper
  names keep cfg-inactive mutations on the host that can execute them without
  narrowing either platform's campaign. Assert that descriptor-relative Unix
  flags are disjoint before combining them, and test the exact creation, open,
  and name-to-identity policies so valid mutations cannot escape detection.
- Define the scoped alpha publication gate separately from the complete RC and
  stable release matrix. Alpha limitations must be recorded and assigned to a
  later blocking milestone, and critical or high security or data-safety
  defects can never be deferred.
- Give the top-level menu names visible space instead of a two-point gap, and
  keep every name clear of the Mode and Theme controls at every expanded width.
- Give both Mode segments one width sized for the longest label, so the switch
  no longer changes shape when the active view changes.
- Accept command-line `--theme` and `--view` values in any letter case.
- Track the update status as one state instead of two independent flags, so the
  status cannot be open and unnamed at the same time.
- Lead the public README with a clean-app stance: privacy first, zero spyware,
  zero telemetry, zero activity logging, free writing, and only the tool you
  asked for, while keeping an honest alpha status and network claims.
- Roadmap version train documents the ordered path from `0.1.0-alpha.1` through
  correctness alpha (`0.1.0-alpha.2`), beta, RC, and first public `0.1.0`.
- Add exact-checksum local M1 filesystem evidence for native NTFS, native WSL2
  ext4, and the Windows-to-WSL boundary, including explicit provenance,
  durability limits, unavailable environments, and remaining milestone gaps.
- Add a reproducible M1 trust-kernel benchmark harness with an exact synthetic
  corpus, process-cold and warm raw samples, recomputable nearest-rank
  percentiles, platform-named peak memory, release binary and four-target
  dependency evidence, bounded schema validation, and a canonical 30-sample
  Windows reference from a clean detached commit.
- Add a pinned cross-platform release workflow with archives, POSIX and
  PowerShell installers, MSI and Homebrew packaging, SHA-256 checksums, a
  target-specific CycloneDX 1.5 SBOM for each release platform, GitHub artifact
  attestations, and a non-publishing dry-run path. Release-tool bootstraps are
  versioned and checksum-pinned, the MSI keeps permanent product identities and
  embeds Apache-2.0 terms, and publication remains an explicit release gate.
- Add a release guide that distinguishes provenance from platform code signing
  and requires exact-commit CI, platform, installer, screenshot, privacy, and
  dogfood evidence before publication.
- Add a reproducible third-party dependency inventory and ship it together with
  the bundled-font license in standalone archives and the Windows MSI.
- Defer static musl archives until non-Cargo runtime licenses and SBOM evidence
  are represented in the validated release payload.
- Add a public vulnerability-reporting policy with a private-reporting path and
  guidance that keeps sensitive details and real documents out of public issues.
- Add persisted System, Light, Dark, Green Screen, and Amber Screen themes with
  deliberate document typography. The specialty palettes retain native text
  shaping and enforce enhanced text, selection, and control contrast in tests.
- Add a fail-closed specialty-palette validator that reconstructs the complete
  standard Dark state after invalid input, and document the safe declarative
  custom-theme boundary.
- Add an early native Markdown Mode with source-backed formatted editing, H1,
  H2, Bold, Italic, Link, Code, List, and Quote actions, plus five conservative
  source diagnostics. Supported heading and inline delimiters remain hidden in
  the active editor while the file stays ordinary Markdown on disk.
- Bundle the variable Inter typeface under the SIL Open Font License so headings
  and strong emphasis use real font weights consistently across platforms.
- Add working About Noter and truthful update-status dialogs, including the
  `noter update` entry point.
- Add locked source-install helpers for PowerShell and POSIX systems with check
  and custom-root modes.
- Add deterministic native README screenshot generation and validation for an
  identical-document Light Text and Markdown pair plus Dark, Green Screen, and
  Amber Screen Markdown captures. The calm non-sensitive demo proves the
  dual-view behavior while each formatted capture keeps the direct editor and
  formatting controls visible without transient focus pixels.
- Add revision-checked edit transactions with exact UTF-8 source expectations,
  exact inverses, directional selections, operation origin, and adapter-supplied
  monotonic timestamps.
- Add Edit-menu Undo and Redo with Ctrl+Z, Ctrl+Y, Cmd+Z, and Shift+Cmd+Z paths.
  History is shared by Text and Markdown modes and bounded by both transaction
  count and retained source bytes.
- Add explicit edit intent and bounded deterministic Undo coalescing. Adjacent
  typing, Backspace, and forward Delete group independently; paste, replacement,
  formatting, conversion, clock regression, selection movement, and resource
  boundaries end the group.
- Add a responsive non-modal Find and Replace bar with bounded literal queries,
  Unicode case matching, next and previous navigation, wrap reporting, match
  counts, and explicit selection or document Replace All scope. Navigation and
  replacement keep keyboard focus in the non-modal controls while restoring the
  visible document selection.
- Add a pure lifecycle reducer for dirty New, Open, Reload, Quit, and native
  close requests, backed by exhaustive transition tests and a fixed-seed
  reference-model property.
- Add Select All to Text Mode and Markdown Mode plus a validated Go To Line
  dialog for Text Mode that navigates LF, CRLF, CR, and mixed files without
  allocating a line index. Markdown selections can span parsed blocks, retain
  direction and exact line endings, and replace only the selected source bytes.
- Add forward and reverse primary-pointer selection across separately rendered
  Markdown blocks. The native interaction preserves exact source boundaries for
  Unicode and hidden syntax, keeps live cross-block feedback, autoscrolls at a
  bounded edge speed, preserves normal touch completion, and cancels cleanly on
  Escape or input loss without changing document bytes. Cancel collapses to the
  drag origin so the application selection cannot retain an aborted multi-block
  range through lagged fallback.
- Add persistent Text Mode word wrap and editor-only zoom from 50 to 300 percent
  with View-menu controls, standard zoom shortcuts, supported pointer
  magnification over the document surface, and a status indication.

### Added

- Add pure external-change classification and a conflict decision reducer that
  compare the trusted load or save baseline with focus-regain and bounded
  focused-timer inspections. Changed, deleted, special, and unreadable outcomes
  prompt Reload Disk Version, Keep Editing, or Save As. Keep Editing never
  rebaselines the expectation, so ordinary Save still fails closed through the
  durable save protocol when the disk version differs. Ordinary Save is paused
  only while the prompt is visible; Save As remains available.

### Changed

- Commit dirty Markdown drafts before selection restore so toolbar formatting
  and unfinished typing cannot be discarded by Find navigation, pointer zoom,
  or other same-frame restore paths. An active draft whose source range becomes
  invalid is kept visible instead of being silently cleared.
- Bind Escape finish to the active editor serial so a same-frame click into
  another block cannot be retired by the previous block's Escape.
- Sort inverted TextEdit character ranges in the bounded input buffer instead of
  panicking if a widget reports an unordered range.
- Replace the separate H1 and H2 Markdown buttons with one fixed-width
  paragraph-style selector for Paragraph and all six ATX heading levels. The
  selector reports the current style accessibly, marks mixed selections
  honestly, and applies idempotent source-backed line edits without changing
  native or mixed line endings. Parser-verified indentation, tab separators,
  and closing sequences preserve visible content; unsupported block structures
  remain byte-exact. Paragraph promotion additionally requires an exact style
  round trip, so ambiguous leading whitespace and trailing closing-style hashes
  report Unavailable instead of losing source. Directional selections remain
  directional, and compact windows place styles in a bounded submenu instead
  of clipping later actions.
- Make the release rehearsal install the Windows cargo-auditable binary from an
  independently checksum-pinned official archive and verify the extracted and
  installed executable hashes. POSIX targets retain their checksum-aware pinned
  installer and versioned receipt validation. This avoids mistaking Cargo
  1.97's own version response for the subcommand version while keeping every
  downloaded payload fail closed.
- Mark the generated third-party HTML license inventory as generated legal
  material for GitHub language analysis. Noter remains a compiled Rust desktop
  application with no WebView, browser engine, HTML interface, JavaScript
  runtime, or Python product path; release-critical maintainer automation is
  now scheduled for parity-verified Rust `xtask` consolidation.
- State Noter's privacy promise directly: no tracking, usage analytics,
  automatic crash uploads, or background activity logging, with no spyware or
  bloatware capabilities hidden behind opt-out settings.
- Bound macOS mutation-test linker input by disabling test-profile debug
  information and limiting test-profile codegen units to 16 in that job after
  Apple clang 21 crashed while linking a mutant even with serialized Cargo
  builds. A second fail-closed crash with stripped objects is retained as
  negative evidence. The complete workspace test scope and 47-candidate
  inventory remain unchanged, ordinary macOS tests retain their normal debug
  profile, and infrastructure-failure validation remains fail closed.
- Make Windows benchmark-command termination synchronous and bounded. The
  harness uses bounded terminate-and-rescan waves to retain identity-checked
  process handles, stop each captured Job Object member, and wait for its
  process object to signal. A final Job Object termination and active-count
  check run under the same deadline before returning the ordinary output-limit
  or deadline error. A distinct shutdown failure reports descendants that do
  not exit in time instead of claiming cleanup succeeded.
- Refine Markdown Mode into a direct word-editor surface. The continuous canvas
  now uses the available window width with only the ordinary editor inset.
  Paragraph and heading styles use one conventional style selector; Bold,
  Italic, links, inline code, lists, and quotes expose real toggle state. Every
  control applies only to the current selection or selected lines.
  Repeated formatting removes only parser-verified simple syntax; malformed,
  asymmetric, multi-backtick, deeper repeated-star, and empty-caret delimiter
  cases fail closed. Empty selections insert blank delimiters instead of
  invented prose. Link never preloads a fake label or URL, validates the exact
  candidate, and preserves complete code-bearing labels when toggled off. Bold,
  Italic, and Link also provide standard focused-editor keyboard paths. The
  formatting bar is permanent and non-modal, with Escape returning an active
  source range to rendered form instead of exposing a prototype-style Done
  control.
- Let the pointer wheel over the live zoom percentage change document zoom
  through the same bounded, non-editing command path used by its buttons,
  keyboard shortcuts, and menu. Clicking the percentage still resets to 100
  percent, and its accessibility value remains current.
- Give Green Screen and Amber Screen deliberate CRT treatment with native
  monospace type, square controls, bounded static scanlines, a restrained edge
  vignette, and theme-specific glass borders. Standard themes reset every
  specialty style. Preserve the complete default font fallback chain so
  Unicode and emoji bytes remain supported while M5 retains native emoji
  appearance validation.
- Rewrite the demo as a quiet proof of the dual-view workflow, then regenerate
  and visually review the complete five-capture README set after removing the
  centered page-like Markdown measure and modal Done control.
- Canonicalize third-party license generation from bounded cargo-about JSON and
  the legal files packaged in every locked dependency. Component expressions
  remain separate from preserved copyright and notice text, and target-gated
  nested notices are included without relying on host-sensitive associations.
  Conventional non-runtime trees and source-code lookalikes are excluded from
  legal-text discovery, while compact third-party notice names and bundled font
  license sidecars remain covered.
- Replace wide text-labeled Markdown formatting controls with compact visual
  controls, grouped by purpose, while retaining full accessible names,
  descriptions, and text labels in the responsive overflow menu.
- Keep the compact formatting layout through 479 pixels, verify every active
  control remains inside its viewport, and render Italic as a deliberate
  typographic icon instead of an ambiguous slash-like glyph.
- Refuse files above the framework editor's current 8 MiB interactive ceiling
  before constructing a complete widget string. The trust-kernel loader keeps
  its separate 64 MiB storage boundary, and M5 retains the 50 MiB release goal.
- Enforce the same interactive ceiling for Text and Markdown typing, paste,
  Replace, and Replace All, with a final restoration guard at the authoritative
  document boundary.
- Update `event-listener` to 5.4.2 so the locked dependency graph clears the
  applicable RustSec advisory.
- Refocus the root README on the product promise, native Markdown interaction,
  screenshots, source installation, release status, and a small documentation
  map. Move contributor workflow and detailed install, update, uninstall, and
  troubleshooting guidance into dedicated documents.
- Refresh the roadmap, design, baseline, mutation evidence, security review,
  UX direction, privacy title, and architecture review so current evidence,
  document ownership, public package metadata, and remaining work agree.
- Make the POSIX source installer report the validated and installed version in
  the same form as the PowerShell installer.
- Place the responsive Text and Markdown mode control and the current Theme
  menu on the upper-right of the application menu row. The second toolbar now
  appears only in Markdown Mode and separates formatting actions from document
  zoom. Visual, keyboard, and accessibility-tree order follow the same
  left-to-right sequence.
- Keep Edit, View, and Help pointer reachable through a compact More menu at the
  420-pixel minimum viewport width.
- Preserve the current directional source selection across Undo, Redo, editing
  mode switches, and safe fallback from an over-budget Markdown projection.
- Map click-and-drag selection in inactive formatted Markdown back to complete
  source spans, including hidden delimiters, escapes, and parser-decoded
  character references, so formatting commands operate on the text the user
  selected. Synthesized text that cannot be mapped without invention remains
  visibly editable as source.
- Commit focused Markdown input before activating another block, finishing the
  active edit, or applying a requested mode change, including when multiple
  input events arrive in one native frame.
- Verify version output and invalid-argument status, standard output, and
  standard error against the installed release executable in both source
  installers.
- Strengthen Help, About, update-status, and modal-close regression coverage
  with pointer, accessibility-tree, and exhaustive state tests. Add adversarial
  Markdown selection tests for cross-block ranges, invalid UTF-8 boundaries,
  non-first-block offsets, and explicit reference-definition styling.
- Report modified state, one-based logical line and Unicode-scalar column, and
  selection size in the responsive status bar.
- Scale native Markdown headings with editor zoom while leaving menus, dialogs,
  toolbars, and status controls at the configured application size.
- Bound Go To Line text, paste, and IME input before the focused widget can
  normalize or retain an oversized payload.

### Security

- Bind every newly created Windows file to the process user's explicit owner SID
  and protected user-and-SYSTEM DACL, then verify both through the opened handle
  before any document bytes are written. Filesystems that ignore or cannot
  report the requested private policy now fail closed and remove the exact open
  zero-byte file; a cleanup failure preserves both native causes and reports the
  possible private artifact separately.
- Add exact token-buffer length boundary tests after focused mutation testing
  exposed three survivors in Windows process-user SID acquisition. The settled
  clean-detached campaign catches all 20 private-security candidates with no
  unviable, missed, or timed-out result and retains machine-readable provenance.
- Bind the complete release workflow, CI workflow, and WiX authoring source to
  reviewed digests, with an independently isolated release-validator step and
  a separate cross-platform test-job digest. This makes commented-out gates,
  inherited shell bypasses, altered shell execution context,
  reordered publication steps, unpinned action syntax, disabled native tests,
  and dynamic MSI-directory redirection fail closed.
- Read dependency legal files through identity-checked descriptors, reject
  symbolic links, Windows reparse points, hard links, directory replacement,
  and observed concurrent mutation, and run the repository-script suite in the
  native Windows CI job.
- Restrict release workflow write, OIDC, and attestation permissions to the
  final host job; validate dispatch tags before shell use; checksum every
  release-tool bootstrap; upload the SBOM through the correct step output; and
  attest the source archive directly. Keep the per-machine MSI rooted in
  protected Program Files so its optional system PATH entry cannot target a
  user-writable directory.
- Restrict publication to the protected `main` branch and prerelease tags until
  M7 is complete. Publish reviewed, attestation-first notes instead of generated
  install commands or direct pipe-to-shell guidance.
- Declare all four target-specific SBOMs as cargo-dist artifacts so the release
  manifest and published asset set agree exactly. Recheck the remote `main` tip
  immediately before atomic tag creation so a concurrent merge cannot publish
  a stale candidate.
- Preserve positional document paths as native operating-system strings during
  command-line parsing. Non-Unicode Unix paths now reach the file loader, while
  non-Unicode option names and non-path values such as `--theme` and `--view`
  fail with controlled diagnostics instead of panicking during process startup.
- Bound text, paste, IME, Enter, and Tab document mutations before the Text and
  Markdown editor widgets can lay out bytes beyond their source budgets. The UI
  reports every truncation and preserves the prefix that fits on a UTF-8
  boundary.
- Track Markdown line-prefix state during the existing render pass so accepted
  64 KiB lines render in linear time instead of repeatedly scanning every prior
  byte for each character.
- Restrict any race-safe Unix displaced-document recovery artifact to
  owner-only mode through its verified open handle. On macOS, remove and verify
  the absence of extended access-control entries before retaining it.
- Bound PNG validation by regular-file type, repository symlink policy, encoded
  size, decoded size, and exact RGBA dimensions. Markdown link checking now
  verifies one opened file identity, refuses path swaps and symlinks, reads
  through that descriptor with an exact size ceiling, and rejects invalid UTF-8
  so untrusted pull requests cannot turn CI validation into an unbounded read or
  decompression operation.
- Escape control characters in rejected command-line values before writing
  diagnostics to a terminal.
- Escape every non-printing Unicode code point in repository link-checker
  diagnostics at the final stderr boundary while preserving ordinary printable
  multilingual text. This prevents untrusted pull-request paths and filesystem
  errors from injecting terminal or CI-log controls.
- Ignore Noter's actual private save and backup recovery siblings, together
  with standard local Python test and coverage caches, so failed-save content
  and generated tooling output cannot be committed accidentally.
- Bind every document observation and reopen to a native no-follow handle. Unix
  uses `O_NOFOLLOW`; Windows opens the final entry with
  `FILE_FLAG_OPEN_REPARSE_POINT`, preserves ordinary sharing, and rejects link
  or reparse metadata before reading content.
- Bound document loading and save-target hashing to the explicit 64 MiB v0.1
  limit, including protection against concurrent file growth.
- Bound Unix extended-attribute snapshots to 4,096 entries and 64 MiB of
  aggregate names and values before value allocation, including macOS resource
  forks.
- Create Windows staging and new files with a protected owner-and-system DACL so
  permissive parent ACLs cannot expose staged document bytes.
- Create macOS staging and new files by requesting mode 0600 and a zero-entry,
  no-inherit ACL in the same `openx_np` operation. Native evidence proves the
  resulting file has true ACL absence while an ordinary control file inherits
  the parent ACE. Defensively remove and verify ACL absence through the live
  descriptor before writing any document bytes, and report the random zero-byte
  sibling if security finalization fails.
- Add a pinned RustSec audit gate to CI.
- Add a pinned weekly and manually dispatchable dependency-security workflow so
  advisory and license-policy checks also run when application code is idle.
- Add an explicit cargo-deny policy and pinned CI gate for dependency licenses,
  registry and Git sources, wildcard versions, advisories, and duplicate-version
  visibility.
- Pin the coverage tool used by CI.

### Fixed

- Stop every Save and Save As after an indeterminate commit until the user
  explicitly reconciles each retained outcome. New and Open preserve the block;
  dismissing its notice only hides the notice. Each record retains the selected
  destination, a 1-KiB display label, and a 4-KiB diagnostic, with a 128-KiB
  encoded-path ceiling and capacity reserved before disk mutation. The bounded
  recovery surface identifies each destination, offers an explicit Copy
  Destination Path action, uses a reversible hexadecimal operating-system
  encoding instead of lossy text for non-Unicode paths, and removes one record
  only after a confirmation that performs no write or retry. Reconciliation of
  the last record clears only its now-stale save-block error. At most 16 records
  can be retained, and no recovery surface performs filesystem identity work
  during repaint.
- Check every live Markdown draft against the structural projection budgets
  before semantic targeting or source-style parsing. Expanded and compact
  toolbar actions defer mutation until all command-state queries finish. Every
  synchronized edit is then checked as a complete document before block
  discovery, so a bounded active range cannot conceal an aggregate source,
  block, or parser-event limit. Inline and link formatting also run the bounded
  projection check on their expanded candidate before semantic validation. An
  adversarial same-frame paste receives one plain bounded layout section,
  commits exact source, and falls back to Text Mode with the specific exceeded
  budget.
- Preserve the final directional source selection when Escape closes an active
  Markdown edit in the same frame as input, allowing shared Undo and Redo to
  restore the correct post-edit caret.
- Use contrast-verified palette error colors in Light and Dark instead of a
  fixed pure red, with direct rendering and actual-surface contrast regressions.
- Reset Go To Line input, validation, and focus when a document is replaced or
  the application leaves Text Mode, and disable Reload while the document is
  Untitled.
- Make Windows private-file resource release and security flag invariants
  directly mutation-testable. LocalAlloc strings now carry their owned
  deallocator, and access, sharing, and security-information masks reject
  overlapping bits while retaining the exact Windows flag values.
- Serialize Cargo build jobs in the focused macOS mutation job after Apple
  clang crashed while linking concurrent workspace test binaries. Mutation
  validation remains strict and the job retains its 90-minute outer bound.
- Render conservative line-wide emphasis-spacing mistakes such as `*text *` as
  intended in Markdown Mode while reporting MD037 and preserving exact source
  until an explicit correction. Flush inactive render runs whenever visible
  style changes so trailing punctuation or whitespace cannot erase emphasis.
- Check the more specific Save As shortcut before Save, use Command on macOS
  and Control on Windows and Linux, and derive displayed shortcut text from the
  same command metadata.
- Return command-line status 2 with actionable usage for invalid arguments, and
  accept `--` before a document path that begins with a dash. A closed standard
  output or error pipe no longer panics the Windows release process.
- Restore the last authoritative document text and reset editor-local state if
  an in-memory edit cannot advance the document revision.
- Track dirty state against the last saved serialized-content fingerprint so
  Undo and Redo can return to clean saved bytes while revisions remain monotonic.
- Bound the synchronous early Markdown projection by source bytes, logical
  lines, line length, block count, block span, and parser events. Over-budget
  files remain unchanged in Text Mode, and Markdown diagnostic counts are
  cached by document generation and revision without retaining a diagnostic
  vector.
- Replace the dirty-document close trap with a Save, Discard Changes, and Cancel
  decision for New, Open, Quit, and native window close.
- Carry valid Text Mode selections across parsed blocks into one contiguous
  source-backed Markdown edit region, preserving direction and exact UTF-8
  boundaries. Invalid or out-of-bounds selections keep Text Mode and leave the
  source unchanged.
- Correlate destructive intents, save completions, and native-close
  authorization with the exact document revision. Unsolicited or stale save
  completions can no longer authorize abandonment.
- Retain indeterminate-save recovery guidance through every dirty-document
  decision and Cancel path, and block every Save and Save As until the user has
  explicitly reconciled that state.
- Keep a link destination visible and selected while it is being edited in
  Markdown Mode, then hide the source target again when the caret leaves it.
- Preserve replacement artifacts whose identity or bytes changed during cleanup.
- Delete Windows cleanup candidates through the exact verified open handle so a
  rebound pathname cannot redirect deletion.
- Keep Unix staging owner-only from creation through atomic exchange, finalize
  metadata after commit, and retain artifacts when safe handle-bound cleanup is
  unavailable.
- Preserve Unix destination metadata from an immutable pre-commit snapshot,
  verify the displaced original after atomic exchange, require its stable
  metadata payload to still match the snapshot, and never apply unratified or
  stale metadata to the committed file.
- Serialize the macOS ACL into the immutable metadata snapshot and replay it
  through the destination descriptor, eliminating temporary ACL paths while
  keeping resource forks and other xattrs inside the bounded snapshot. Treat
  macOS `ENOENT` from `acl_get_fd` as a distinct absent state, replay it with the
  native remove-ACL sentinel, and verify true absence. Record the native kernel
  behavior that replaying explicit zero-entry ACL text canonicalizes to absence.
- Surface exact save cleanup and durability warnings instead of a generic
  success warning.
- Process same-frame editor input before file commands and native close checks.
- Enforce the 64 MiB serialized-document ceiling before load, transaction,
  whole-text replacement, single Replace, and Replace All allocation, including
  the UTF-8 BOM boundary.
- Bound Find and replacement text before focused widgets receive text, paste, or
  IME commit events. Keep Find-field Undo local and restore document focus when
  the bar closes.
- Carry the exact pre-dialog Save As target expectation through hard-link
  confirmation so a rebound destination conflicts instead of being overwritten.
- Preserve creation-time identity failures and retained-sibling cleanup guidance
  as distinct typed errors.
- Detect a same-authority Windows staging mutation before replacement or during
  the final handoff, and classify postcommit mismatch as indeterminate.
- Make About Noter open a truthful project dialog and state the exact limits of
  the current Markdown implementation.
- Preserve editor focus and the exact source selection when switching from Text
  Mode to Markdown Mode or invoking a formatting control. A first click or drag
  on formatted content now activates that range in the same frame.

### Engineering

- Limit test-profile debug information while retaining optimized test code, so
  the growing native UI regression suite does not exhaust the MSVC PDB linker
  limit on Windows.
- Remove the redundant secondary root instruction stub so `AGENTS.md` remains
  the single repository working agreement.
- Verify implementation commit `08fd8a5` in exact-commit nine-context run
  [30702655806](https://github.com/blisspixel/noter/actions/runs/30702655806).
  Hosted Linux coverage is 93.02 percent for the whole workspace and 94.36
  percent for the UI-independent trust kernel. Linux, both required Windows
  mutation shards, and macOS classify 970, 939, and 47 candidates respectively
  with no miss, timeout, or recognized infrastructure failure.
- Verify implementation commit `1988337` in protected nine-context run
  [30606904746](https://github.com/blisspixel/noter/actions/runs/30606904746).
  Hosted Linux runs 411 Rust tests at 93.38 percent whole-workspace and 94.44
  percent trust-kernel line coverage. Linux, both required Windows mutation
  shards, and macOS classify 967, 901, and 47 candidates respectively with no
  miss, timeout, or recognized infrastructure failure.
- Exercise the whole-document replacement size decision at a small injected
  boundary, distinguishing the accepted limit from an oversized replacement
  before diffing without multiplying a 64 MiB fixture across mutation runs.
- Split Windows mutation enforcement across both deterministic cargo-mutants
  shards. Both shards remain required, preserving the complete filtered
  candidate set while keeping each job inside the runner time bound.
- Make Undo and Redo shortcut tests select the simulated operating system
  explicitly, so Windows and macOS conventions are verified independently of
  the runner host.
- Add public contribution and development guides and require them in the CI
  documentation inventory. Local documentation validation now checks
  GitHub-style heading fragments and rejects links that escape the repository
  as well as missing paths.
- Route plain-text input, direct formatted Markdown input, and Markdown
  formatting through the same atomic document mutation boundary. Add fixed-seed
  512-case reference-model properties for single replacements, ordered
  multi-edit transactions, and arbitrary Undo and Redo sequences.
- Route Replace and Replace All through the same revision-checked transaction
  authority, calculate bounded results before allocation, and compare literal
  search plus lifecycle command sequences with fixed-seed reference models.
- Measure the current Windows-local source checkpoint at 95.58 percent line
  coverage for the UI-independent trust kernel and 93.49 percent for the
  complete workspace. The 413-test suite includes 100 percent line coverage for
  lifecycle and logical-line navigation, 99.15 percent for transactions, 98.83
  percent for history, and 97.29 percent for literal search.
- Record a complete 256-candidate mutation campaign for the M3 transaction,
  Undo, literal-search, logical-line navigation, and lifecycle core. The settled
  exact-commit run catches all 216 compiling mutations, classifies 40 genuine
  compiler rejections, has no survivor or timeout, and passes the independent
  infrastructure-failure validator.

- Upgrade eframe and egui to 0.35 while retaining restricted features and
  enabling current shaping, hinting, theme-aware font transfer, and subpixel
  placement behavior. Replace the secondary Markdown renderer with one
  pre-layout native projection built directly from `pulldown-cmark`, reducing
  the dependency graph while keeping active and inactive content on the same
  real-weight style mapping.
- Lock the renderer's distinct light-background and dark-background
  coverage-transfer behavior with a regression test.
- Define and enforce repository-wide code-quality and evidence standards.
- Enforce Ruff linting and formatting for repository validation scripts in CI,
  and normalize text files to LF across supported development platforms.
- Keep local automation state and runtime logs in ignored dedicated directories.
- Remove obsolete tracked automation metadata and commented-out build or CI
  plans.
- Expand mutation enforcement through the native platform adapter with a macOS
  job and a current 741-candidate supported-platform union with no gap. Hosted
  run 30213398323 completed the 49-candidate macOS scope without a survivor and
  exposed only Linux decision-coverage gaps plus two shared line-scanner
  timeouts. The settled local correction removes mutable progress arithmetic,
  gives repeated native decisions exact named predicates, and retains all
  supported-platform candidates across Linux, Windows, and macOS. Exact-commit
  run 30221793209 passes the complete matrix: Linux 617 total with 438 caught,
  Windows 557 total with 381 caught, and macOS 49 total with 43 caught. Every
  remaining candidate is a validated compiler rejection; no scope has a miss or
  timeout.
- Give Windows mutation tests a 60-second minimum test-process timeout after a
  prior hosted run timed out one mutant even though its truth-table test had
  already failed. A focused rerun catches all four mutations of that predicate;
  the 90-minute outer job limit remains unchanged.
- Reject linker, compiler, storage, process, and tool-lock infrastructure
  failures that cargo-mutants would otherwise classify as unviable. Normalize
  ANSI-decorated logs and reject clang linker signal crashes after post-run
  review found one hidden in the otherwise green run 30219731527; corrected run
  30221793209 catches that mutant and passes the strengthened validator.
- Close a focused 58-candidate Markdown diagnostics campaign with a composite
  result of 55 caught and three genuine compiler rejections after isolating and
  rerunning one Windows linker-lock failure.
- Close focused mutation campaigns for lifecycle and save-result decisions with
  26 of 26 candidates caught, and for final native Markdown editing and
  rendering with 80 of 88 candidates caught plus eight genuine compiler
  rejections. Both final reports pass infrastructure validation with no miss or
  timeout.
- Close the focused 16-candidate final-entry observation campaign with 12
  candidates caught and four genuine compiler rejections. A first pass exposed
  one handle-kind truth-table gap; the settled rerun has no miss, timeout, or
  infrastructure failure.
- Maintain measured fixed-seed line coverage at 93.73 percent for the trust
  kernel and 89.49 percent for the complete workspace. The Windows-local suite
  contains 208 tests, and CI enforces respective 90 and 80 percent floors.
