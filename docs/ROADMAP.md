# Noter Roadmap

**Updated:** 2026-12-27

**Current checkpoint:** [0.1.0-beta.2.6](evidence/beta2.6-publication-2026-12-27.md)
was published on 2026-12-27 from `1f2eca8b91d7e76b6b0aecdd953b1117d4724be1`.

**Previous checkpoint:** [0.1.0-beta.2.5](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.5)
was published on 2026-12-22 from `6de6c0542ccb8a990e5c774851b92d1a47ad0056`.
See the [publication checks](evidence/beta2.5-publication-2026-12-22.md) and
[changelog](../CHANGELOG.md).

**Earlier evidence:** published `0.1.0-beta.2.4` on 2026-12-08 from
`07d40c88576932c1e43b72fd6bd784cafee7685b` (see the
[beta.2.4 publication record](evidence/beta2.4-publication-2026-12-08.md)), and
`0.1.0-beta.2.2` on 2026-10-13 from
`e835efb9a7efd2f3d417d6e8558d90c59bed8259`.
The [publication record](evidence/beta2.2-publication-2026-10-13.md) binds that
tag. It does not complete M4-H1, the M5 gate, or continuous Markdown. The
published predecessor is `0.1.0-beta.2.1` on 2026-10-13 from
`4753953bd1748089752b7a173230e4909a5a723c`.
The [beta.2.1 publication record](evidence/beta2.1-publication-2026-10-13.md)
binds that tag.
The [beta.2 publication record](evidence/beta2-publication-2026-10-11.md)
remains the earlier checkpoint.

**Release objective:** a trustworthy, focused editor for `.txt` and `.md` files
with classic notepad ergonomics, native Markdown editing, explicit Markdown
quality tools, private local operation, and straightforward installation and
updates on Windows, macOS, and Linux.

This file defines sequence, version checkpoints, and exit criteria. Product
behavior belongs in [REQUIREMENTS.md](REQUIREMENTS.md), the Markdown experience
in [MARKDOWN.md](MARKDOWN.md), installation and update behavior in
[INSTALLATION.md](INSTALLATION.md), and implementation detail in
[DESIGN.md](DESIGN.md). Evidence belongs in the dedicated baseline, security,
mutation, benchmark, and release records.

## Version train

Crate version numbers mark product checkpoints. Milestone labels (M0 through M7) name
workstreams inside those checkpoints. A version is only claimed when its exit
criteria and evidence land on one immutable green commit.

| Version | Product meaning | Primary milestones | Status |
| --- | --- | --- | --- |
| `0.1.0-alpha.1` | Engineering alpha: durable save, edit core, early Markdown, themes | M0 complete; M1 through M4 and M6 partial | Prior crate checkpoint |
| `0.1.0-alpha.2` | **Correctness alpha:** safe to dogfood for real notes with backups on supported local state roots | Recovery, clipboard, overwrite confirm, first-contact honesty, and alpha evidence | **Published 2026-08-29** |
| `0.1.0-beta.1` | Terminal interface preview, installer scripts, caret and Markdown Enter refinements | Planned M4-H1, M5 gate, and M6 continuous editing did not land | **Published 2026-09-25** |
| `0.1.0-beta.2` | **Focused beta hardening:** make existing surfaces safer | Terminal save, input, drawing, recovery, installer, and Linux desktop fixes; scoped evidence | **Published 2026-10-11**; [verification](evidence/beta2-publication-2026-10-11.md) |
| `0.1.0-beta.2.1` | **Scoped follow-up:** name retained save warnings, guard invalid word deletion, refuse known volatile Linux recovery roots, and record current-adapter and RTL evidence | No M4-H1, M5, or continuous-Markdown exit | **Published 2026-10-13**; [verification](evidence/beta2.1-publication-2026-10-13.md) |
| `0.1.0-beta.2.2` | **Scoped follow-up:** bound retained save siblings and delete only a verified handle | No M4-H1, M5, or continuous-Markdown exit. #59 stays open on Unix | **Published 2026-10-13**; [verification](evidence/beta2.2-publication-2026-10-13.md) |
| `0.1.0-beta.2.3` | **Scoped follow-up:** `eframe` 0.38 / Rust 1.100.1, per-file retained copies, Windows ESC wait, word count, themes overhaul + user theme files, explicit GitHub updater | No M4-H1, M5, or continuous-Markdown exit | **Published 2026-12-08**; [verification](evidence/beta2.3-publication-2026-12-08.md) |
| `0.1.0-beta.2.4` | Scoped follow-up with Markdown diagnostics and formatting, M5 viewport prototype, sticky formatting and terminal grapheme widths | No M4-H1, M5 widget swap, or continuous-Markdown exit | **Published 2026-12-08** with [verification](evidence/beta2.4-publication-2026-12-08.md) |
| `0.1.0-beta.2.5` | Scoped follow-up with UAX #29 word boundaries/navigation, Myers Format Markdown diff, inspect-only Unix retained siblings, ARM64 macOS baseline, and pre-release audit hardening | No M4-H1, M5 widget swap, or continuous-Markdown exit | **Published 2026-12-22** with [verification](evidence/beta2.5-publication-2026-12-22.md) |
| `0.1.0-beta.2.6` | Terminal Markdown review, changed-row output, sparse formatting undo, optional paper theme | [Scoped verification](RELEASE_READINESS.md) | [Published 2026-12-27](evidence/beta2.6-publication-2026-12-27.md) |
| `0.1.0-beta.3` | Production editor foundation and continuous Markdown | Complete M4-H1 matrix, M5 gate, and M6 continuous editing | After beta.2.6 |
| `0.1.0-rc.1` | Release candidate: install, update, full Markdown quality, matrices | M6 quality engine; M7 distribution; full platform matrices; dogfood window starts | After beta.3 |
| `0.1.0` | First public-quality release | Every v0.1 requirement in REQUIREMENTS has evidence | After successful RC dogfood |
| `0.2.x` and later | Post-release work only after explicit ratification | Deferred non-goals from REQUIREMENTS become in-scope only by decision | Not planned yet |

`Verified` means the implementation and every named automated, manual, and
documentation artifact exist on the same green commit. Local implementation is
not verification.

Alpha.2 recovery support is limited to a normally permissioned, local,
owner-controlled per-user state root. Group-writable or ACL-shared directories
and redirected, synchronized, network, removable, or weak-filesystem state roots
remain outside this prerelease boundary.

## Order of operations

Work proceeds in this dependency order. Later items do not start until earlier
safety foundations are dogfoodable, except pure library and evidence work that
does not expand unsafe UI surface.

### Toward `0.1.0-alpha.2` (correctness alpha)

1. **Done:** Wire M4 recovery into the application: schedule dirty persist,
   startup Restore / Discard / quarantine notice, delete on Save or Discard,
   visible persist failure.
2. **Done:** Complete external-change overwrite: second confirmation before
   replacing a detected disk revision; Keep Editing still never rebaselines.
3. **Done:** Finish M3 clipboard command path: Edit-menu Cut / Copy / Paste
   share one path with platform shortcuts and `EditTransaction` intent.
4. **Done in tree:** M3 navigation and long-session gaps: pure caret policy,
   long-session history fixture, Text Mode and Markdown active-block platform
   keyboard policy. Cross-platform manual keyboard evidence remains.
5. **Done:** first-contact cost and command-line honesty: an idle window sleeps
   instead of holding a core, an unopenable startup path fails closed on the
   command line, and `noter update` names its own window. Idle cost is measured
   on Windows only; the other supported platforms remain open evidence.
6. **Partial:** remaining M1 filesystem fixtures as environments allow: macOS,
   SMB, cloud-sync, removable, weak FS, second-identity, crash-persistence.
   This deferral covers document I/O evidence and does not extend recovery-state
   support to those environments. It does not block dogfood on platforms already
   covered. Evidence:
   [M1_FILESYSTEM_EVIDENCE.md](M1_FILESYSTEM_EVIDENCE.md).
7. **Partial:** M2 installed-product evidence: disposable Windows source
   install recorded; interactive About GUI and packaged installers remain open.
   Evidence: [M2_INSTALLED_EVIDENCE.md](M2_INSTALLED_EVIDENCE.md).
8. **Done:** release gate.
   [ALPHA2_CORRECTNESS_MATRIX.md](ALPHA2_CORRECTNESS_MATRIX.md) records the
   implementation commit, local gates, and a 2026-08-23 Windows live
   GUI pass covering exact empty dirty recovery persistence, force-kill,
   restart offer, exact restored editor text, successor transfer, explicit
   discard, and clean dual-lease removal.
   Interactive non-Windows GUI smoke was deferred to beta.1 because
   that release host had no interactive non-Windows desktop. The remaining
   observations are now beta.3/RC gates. Alpha.2 remains a
   prerelease. Exact-head hosted Windows, Linux, and macOS CI passed on
   `dbb419f`, and `v0.1.0-alpha.2` was published from that exact protected-main
   tip on 2026-08-29 with archives, a Windows MSI, checksums, four
   target-specific SBOMs, and GitHub build provenance for every asset.

### Toward `0.1.0-beta.2`

8a. **Done in tree: beta hardening** of what beta.1 shipped. The launch
    decision opens the window on macOS; the terminal interface no longer
    exits after a failed save, draws untrusted text inertly, keeps the caret
    on characters, decodes input across reads, restores the terminal after a
    panic, and shares the window's bounded Undo and crash recovery, checked
    in a real pseudo-terminal by `scripts/check_tui_pty.py` on Linux and
    macOS CI; a missing Linux window library is named instead of aborting;
    the installer scripts work; the window draws any script with local
    fonts; and a keystroke's document-core cost is proportional to the edit.
    Exact-head CI passed on `e3247c1`, including every mutation shard, and
    it merged to protected `main` as `7e4edb3` on 2026-09-26.
8b. **Done: scoped beta.2 published on 2026-10-11.** The explicit
    2026-10-11 checkpoint decision in [REQUIREMENTS.md](REQUIREMENTS.md)
    separates beta.2 from the larger editor project. Issues #45 through #47
    are closed; #44 stays open for the postponed native Hyprland retest.
    Exact-head PR and main-push CI, coverage, all native mutation workers,
    artifact dry run, and public package/provenance verification passed.
    [Publication evidence](evidence/beta2-publication-2026-10-11.md) and
    [release readiness](RELEASE_READINESS.md) retain the focused native results
    and deferred environment matrix. No broader platform, large-file, or
    continuous Markdown exit criterion is marked Verified by this release.

### Toward `0.1.0-beta.2.1`

8c. **Published on 2026-10-13** from
    `4753953bd1748089752b7a173230e4909a5a723c`.
    [Publication evidence](evidence/beta2.1-publication-2026-10-13.md) binds the
    tag, public assets, and attestations. This checkpoint names retained save siblings
    in the terminal, refuses tmpfs, ramfs, and hugetlbfs recovery roots before
    recovery writes, and ignores an out-of-range shaped cursor during word
    deletion. The Windows installer keeps package sequence 0.0.5 through the
    cargo-wix version override. The current-adapter CPU samples and the RTL accessible-text
    failure are evidence, not an M5 decision. Confirmed removal of retained
    siblings is not included: portable Unix deletion is still name-based, and
    a shared parent can race. Issues #44, #50, #51, #52, #53, #54, #59, and
    #60 stay open. No beta.3 exit criterion is marked Verified.

### Toward `0.1.0-beta.2.2`

8d. **Published on 2026-10-13** from
    `e835efb9a7efd2f3d417d6e8558d90c59bed8259`.
    [Publication evidence](evidence/beta2.2-publication-2026-10-13.md) binds the
    tag, public assets, and attestations. A destination that already holds
    eight exact retained `.noter-save-<32 lowercase hex>.tmp` names refuses
    another in-place save.
    The refusal creates nothing, deletes nothing by name, leaves the open
    document unreplaced, and leaves Save As available. A confirmed window or
    terminal action removes a sibling only after reopening it, matching its
    identity, and seeing one link. Windows deletes that handle. Unix keeps the
    file. The Windows installer package sequence is 0.0.6. Issues #44, #50,
    #51, #52, #53, #54, #59, and #60 stay open. No beta.3 exit criterion is
    marked Verified.

### Toward `0.1.0-beta.2.3`

8e. **Published 2026-12-08 (`3b1666e`, MSI sequence `0.0.7`).** Upgrades the Rust toolchain
    to 1.100.1 and the desktop/font stack to `eframe` 0.38.0, `skrifa` 0.50.0,
    and `rfd` 0.18.0; scopes the eight-copy retained sibling limit per
    destination filename (#107); implements Windows timed console input wait
    for split Escape sequences (#104); adds shared Unicode word counts in GUI
    and TUI (#111); adds actionable missing-file CLI guidance (#108); overhauls
    window themes with Dark default, paired Dark/Light slots, user `.toml`
    theme files, hover preview cards, and `noter theme` CLI (#78, #83); adds
    explicit user-initiated SHA-256-verified GitHub release updates (#115); and
    records the refreshed 2026-12-07 Windows M5 CPU baseline receipt. See
    [verification](evidence/beta2.3-publication-2026-12-08.md).

### Toward `0.1.0-beta.2.4`

8f. **Published 2026-12-08 (MSI sequence `0.0.8`).** Includes the M6 Markdown quality
    engine and Format Markdown (#54), M5 rope-backed 50 MiB viewport slice
    (#51), FR-117 sticky formatting (#52), ADR-0007 (#59), quantitative core
    algorithmic upgrades (touched-span dirty check, early-exit EOL tie-break,
    per-match Replace All undo, Clopper-Pearson latency certification,
    incremental word counting, cached TUI LineTable, extended grapheme cluster
    terminal widths across #123/#124/#125), two independent security/correctness
    and UI/UX refinement rounds, refreshed native screenshots, and dependency
    updates (`blake3` 1.8.9 removing `arrayref`, `windows-sys` 0.101, `regex`
    1.13.2, `thiserror` 2.0.21, `unicode-width` 0.2.3, `proptest` 1.12.0,
    `libc` 0.2.191, `xattr` 1.7.0). No beta.3 exit criterion is marked Verified.

### Toward `0.1.0-beta.2.5`

8g. **Published 2026-12-22 (MSI sequence `0.0.9`).** Carries the post-beta.2.4
    trust-kernel, M6, retained-sibling, installer, and pre-release audit
    hardening items below; see
    [verification](evidence/beta2.5-publication-2026-12-22.md). No beta.3 exit
    criterion is marked Verified:

- Unified Unicode UAX #29 (`unicode-segmentation`) word counting and word
  navigation across `src/core/word_count.rs`, `src/core/navigation.rs`,
  `src/tui/mod.rs`, and the desktop editor, with bounded 16 KiB context
  incremental recounts, streaming 8 KiB rope scans, ASCII-run collapsing for
  oversized runs, randomized 5,000-edit oracle parity, an exhaustive 20-class
  sync-boundary soundness proof, and NFC/NFD byte preservation (`#125`).
- Upgraded `Format Markdown...` line diffing (`compute_line_diff`) to Eugene
  Myers' `O((N + M) * D)` shortest edit script (`MAX_MYERS_EDIT_DISTANCE = 512`)
  with reconstruction/optimality proptests, hardened format diff previews
  (blank-line markers, trailing space/tab visualization, control/bidi escaping,
  and 240-scalar caps), offloaded status-bar `Markdown checks` above 64 KiB to
  the background worker (routed through `analyze_quality` across all rule
  toggles and YAML/TOML front matter), and added an Obsidian-style
  preservation fixture in `tests/markdown_conformance.rs` (`#54` remains open
  for M5/M6 editor parity).
- Updated the GUI retained-sibling surface on Unix to inspect-only mode with
  sanitized basenames and `Copy path` instead of a non-functional removal CTA,
  keeping verified handle cleanup on Windows (`#59` remains open while
  `docs/adr/0007-unix-retained-save-cleanup.md` stays Proposed).
- Recorded Apple Silicon ARM64 (`aarch64-apple-darwin`, M1-class hardware) as
  the intended macOS baseline in requirements, installation, and manual
  test-matrix docs with native hardware checks marked Pending (`#53`), and
  hardened theme-folder launching plus `.sha256` sidecar validation across the
  updater and installers.
- The shared status tracker labels the previous total while a recount is
  pending and pairs selection counts only with a current total (#134).
  Find help explains simple case folding and separate combining accents.
- Terminal line lookup uses the rope index. Search highlighting consumes
  ordered matches as the viewport draws. Oversized prompt input requires
  a reset or cancellation before submission.
- The source installers check POSIX destinations before staging (#137) and
  preserve competing Windows backups. The README links to the other three
  native captures in the [theme gallery](THEMES.md#screenshots) (#138).
- A Windows retest with egui 0.38.1 and the identified Arial fixture still
  exposed 59 characters for 52 source characters (#60). The word deletion
  and Undo fixture passed. Visible caret placement (#69) remains open.

### Toward `0.1.0-beta.3`

**Split terminal input (#104).** The decoder holds a lone ESC for 100 ms on
both Unix and Windows. On Unix (`poll`) and Windows (`WaitForSingleObject`
plus `PeekConsoleInputW` / `ReadConsoleInputW` draining non-VT records), a
following arrow, mouse, or paste sequence completes instead of being inserted.
The chunking property includes a cut after ESC, the Linux and macOS PTY checks
verify split `ESC` + `[A` and bare Escape deadline behavior, and pure Windows
console-record helpers cover key-down, key-up, modifier, focus, resize, and
hover records.

9. **Complete M4-H1 recovery namespace binding:** verify and retain the state and
   recovery directory identities and access policy, route operations through
   held directory handles, reject unsupported roots before writing recovery
   content, and close the Unix pathname-operation contract with native race
   fixtures and an ADR.
10. **Execute the M5 editor feasibility gate**: rope-backed or proven bounded
    path, IME, AccessKit, display scale, 50 MiB corpus route.
11. **Expand Markdown to continuous whole-document editing** on the production
    editor foundation (still source-backed; no proprietary model).

The next execution slices are deliberately bounded:

| Order | Deliverable | Completion evidence |
| --- | --- | --- |
| 1 | Reuse the [M4 fixture inventory](M4_RECOVERY_EVIDENCE.md), then implement only uncovered storage/race cases in [#50](https://github.com/blisspixel/noter/issues/50). | Exact-commit native assertions, adverse preconditions, recovery after restart, full CI/mutation gates, and two independent reviews. Distinct-user and real-root gaps remain open until exercised. |
| 2 | Prepare [M5 frozen inputs](M5_EDITOR_EVIDENCE.md), then instrument the current adapter in [#51](https://github.com/blisspixel/noter/issues/51). | Frozen 1/8/50 MiB inputs; raw current-adapter samples within its 8 MiB limit; accessibility inactive/active cost; no unsupported launch or frame claims. |
| 3 | Execute the existing one-week semantic/layout/native-input gate in #51. | Same-corpus comparison, differential correctness, native IME and accessibility, and all stated budgets before an architecture decision. |
| 4 | Build continuous Markdown in [#52](https://github.com/blisspixel/noter/issues/52) on the accepted editor. | Whole-document interaction, exact-source transactions, Undo, and native input/accessibility evidence. |

Input preparation and pure library experiments may proceed while native M4
environments are pending. M4-H1 remains a prerequisite for expanded UI file
limits. The [Omarchy retest](https://github.com/blisspixel/noter/issues/44#issuecomment-8092241466)
closed #44 on Hyprland 0.57.2 at scale 1.5. At `80ca9b6`, clean and dirty
Wayland windows each answered all 80 compositor pings during two minutes
off screen. The dirty window saved the edit after returning. The original
scale 2 AMD configuration was unavailable.
The RC quality, packaging, and dogfood work remains in
#54 and #53 after these beta.3 gates.

The [Linux ARM64 measurements](M5_EDITOR_EVIDENCE.md#linux-arm64-baseline-on-2026-12-26)
show the cost of AccessKit updates at 1 and 8 MiB on Omarchy.
The [recorded CPU baseline](M5_EDITOR_EVIDENCE.md#recorded-windows-baseline)
identifies whole-document AccessKit updates as a current-adapter bottleneck;
it does not pass the native M5 gate. [#60](https://github.com/blisspixel/noter/issues/60)
also tracks native RTL accessible-text duplication. Bundled-font headless
source-equality checks pass; the additional identified local-font fixture
reproduces 52-versus-59 TextRun characters. The
[negative evidence](M5_EDITOR_EVIDENCE.md#accessible-text-fidelity) distinguishes
that headless reproduction from native accessibility and keeps #60 open for a
repair. The same evidence records separate Hebrew and Arabic TextRun
failures and a Hebrew click at offset 1 that edited offset 3 (#69).
[#59](https://github.com/blisspixel/noter/issues/59) tracks actionable
retained-save warnings and safe explicit cleanup. Cleanup must preserve raced
external revisions and cannot delete files by a guessed name or glob.
The terminal now retains the latest committed save's complete warning messages
in a scrollable Ctrl+R view; exact native Linux sibling names are regression
tested. A destination refuses a new in-place save at eight retained sibling copies
scoped to that destination filename (`.noter-save-<16hex>-<32hex>.tmp`, plus
legacy untagged `.noter-save-<32hex>.tmp` siblings), so one frequently saved
file does not block unrelated notes in the same folder (#107). That refusal
leaves the open document unreplaced, does not delete by name, and leaves Save
As available. A confirmed action deletes only a re-verified single-link
sibling by handle. On Unix where handle deletion is unsupported, the terminal
explains manual inspection and removal and lists retained paths, while refusal
explains the eight-sibling limit and names the folder. Automated Unix cleanup
remains open for design (#59).
Neither dismissing that view nor a later clean save deletes an earlier artifact.

The bounded buffers also preserve all source bytes when RTL shaping exposes
an invalid cursor to word deletion. Active buffer regressions and an explicitly
invoked identified-font Text Mode mouse/key fixture cover the guard and shared
Undo/Redo. This does not close #60's accessibility or native bidi acceptance.

### Toward `0.1.0-rc.1` and `0.1.0`

12. **[Complete M6 quality engine](https://github.com/blisspixel/noter/issues/54)**: conformance, diagnostics, Format Document
    with diff and semantic equivalence, async revision-tagged parse.
13. **[Complete M7 distribution](https://github.com/blisspixel/noter/issues/53)**: signed/attested artifacts where credentials
    exist, clean-machine install/upgrade/uninstall, updater policy.
14. **[RC dogfood](https://github.com/blisspixel/noter/issues/53)**: minimum 14-day multi-person, multi-platform use without
    data loss; then publish `0.1.0`.

### After `0.1.0`

15. Only ratified post-release work. Non-goals in REQUIREMENTS stay out unless
    product decision and a new roadmap entry promote them.

## Milestone status

| Milestone | Outcome | Status |
| --- | --- | --- |
| M0 | Truthful, reproducible engineering foundation | Verified |
| M1 | Document and durable I/O trust kernel | In progress |
| M2 | Usable prototype shell, themes, and update entry points | In progress |
| M3 | Editing transactions, undo, search, and text commands | In progress |
| M4 | Lifecycle, recovery, and external-change handling | In progress |
| M5 | Production editor, accessibility, and performance | Gate specified for beta.3 after M4-H1 matrix |
| M6 | Native Markdown editor and quality engine | In progress |
| M7 | Cross-platform distribution and first public-quality release | Planned |

## Published checkpoint: `0.1.0-beta.1`

`0.1.0-beta.1` was published on 2026-09-25 with a terminal interface preview
and installer scripts, but without the M4-H1, M5, and M6 work this roadmap had
placed before it. A later review found that the preview could lose text on a
failed save, had no crash recovery, and wrote untrusted text to the terminal,
and that the documented installer commands failed. Item 8a records the
merged hardening; the version table records the correction. The approved
2026-10-11 decision scopes beta.2 to that hardening and moves full M4-H1
verification, the M5 gate, and continuous Markdown editing to beta.3. Unsupported
recovery environments stay unsupported, and known safety defects remain
publication blockers.

## Previous checkpoint: `0.1.0-alpha.2` correctness alpha

That product checkpoint was a dogfoodable correctness alpha, not a claim
of public-release completeness. Kill-process recovery, clipboard parity,
conflict overwrite confirmation, and the alpha trust evidence are included when
the state root meets the supported local, owner-controlled boundary above. M4-H1
namespace binding and M5 through M7 remain first-release work after this
checkpoint.

The current tree already has deterministic Undo coalescing, bounded Find and
Replace, the pure lifecycle reducer, external-change Reload / Keep Editing /
Save As / overwrite second-confirm, Markdown document-wide and cross-block
selection, pure recovery scheduling with epoch-correlated persist, versioned
recovery records, an owner-restricted durable recovery store within the alpha.2
state-root boundary, application wiring that
schedules dirty persist, offers startup Restore / Discard, deletes on Save or
Discard, and shows persist failure, and Edit-menu Cut / Copy / Paste on the
shared edit-command path, pure caret navigation for character, word, line home
and end, and document units, a long-session undo history bound fixture, and
platform keyboard policy that routes word / Home-End / document gestures
through that pure path in Text Mode and the Markdown active block. Recovery
record cleanup now preserves the process-lifetime live lease, ownership errors
fail closed, identity changes keep worker epochs monotonic, and stale UI
completions cannot delete newer records. Each identity now has two independent
fact-bound lease paths, cleanup and identity rotation wait behind a FIFO worker
fence, and schema v1 metadata cannot suppress authenticated schema v2 state.
Unix persistence binds the parent directory, consumes its exact open stage with
a descriptor-relative rename, and ratifies the consumed identity after commit.
Windows uses deterministic per-instance stage and backup slots, exact
destination and predecessor reconciliation, and handle-bound cleanup.
External Keep Editing is bound to one exact successful observation rather than
a broad conflict class. Text Mode and active or inactive Markdown now project
LF, CRLF, CR, and mixed source as logical rows without rewriting untouched
terminators. Text Mode and the active Markdown source editor keep selection and
clipboard operations bound to exact source offsets, while Enter, paste, and IME
input in either active editor preserve exact source-byte ceilings. Markdown
automatic Enter and inline
reopening are preflighted against the active source budget so an oversized
operation cannot remove an existing suffix. The alpha.2 correctness record in
[ALPHA2_CORRECTNESS_MATRIX.md](ALPHA2_CORRECTNESS_MATRIX.md) includes the live
Windows force-kill and restore result. Interactive non-Windows GUI smoke was
deferred to beta.1 in that historical evidence; remaining observations are
beta.3/RC gates. Optional
additional M1 and M2 environments remain valuable but do not block this
careful prerelease dogfood checkpoint.

## Product boundaries

- One document per window.
- Ordinary UTF-8 `.txt` and `.md` files remain the on-disk format.
- No accounts, telemetry, cloud sync, remote Markdown content, plugin system, or
  hidden document transformation.
- Native Markdown views are projections of source, not a proprietary rich-text
  model.
- System, Light, Dark, Green Screen, and Amber Screen are the supported built-in
  theme set for the first release.
- Update networking is explicit, release-only, and carries no document data or
  persistent identifier.

## M0: Truthful Foundation

**Outcome:** the repository builds reproducibly, states its real status, and
enforces basic quality gates.

Completed work includes the pinned Rust toolchain, warning-free CI, strict
format and Clippy checks, coverage enforcement, dependency cleanup, a coherent
source layout, and documentation that distinguishes Planned, In Progress, and
Verified. Historical M0 evidence is recorded in [BASELINE.md](BASELINE.md).

**Exit:** complete.

## M1: Document and Durable I/O Trust Kernel

**Outcome:** loading and saving preserve supported bytes and metadata, classify
conflicts and uncertain commits correctly, and fail without silently losing the
original or staged recovery information.

### Scope

- strict UTF-8 and UTF-8 BOM handling;
- exact LF, CRLF, CR, and mixed-EOL preservation;
- immutable revisions and content fingerprints;
- bounded stable-handle loading and external-version observation;
- private unpredictable same-directory staging;
- atomic platform replacement and exclusive new-file installation;
- ratified metadata transfer on Linux and macOS;
- native metadata merge and handle-bound cleanup on Windows;
- hard-link, final-link, read-only, and special-file policy;
- exact Committed, Conflict, Not Committed, and Commit State Unknown outcomes;
- file and parent durability reporting; and
- bounded metadata and document resource use.

### Current state

Most automated trust-kernel behavior is implemented. Native macOS evidence
exposed ACL-absence handling and inherited-ACL staging risk, while hosted
mutation evidence exposed repeated native decisions plus mutable line-scanner
progress arithmetic. Each defect has a focused regression. The historical
741-candidate supported-platform union is recorded in
[M1_MUTATION_EVIDENCE.md](M1_MUTATION_EVIDENCE.md).

The historical implementation checkpoint at commit `08fd8a5` is retained below.
Exact-commit workflow-dispatch run
[30702655806](https://github.com/blisspixel/noter/actions/runs/30702655806)
passes all nine Windows, macOS, Linux, documentation, dependency, coverage, and
mutation contexts for exact commit
`08fd8a5e074da6a88e12e5fcc9c7908d148b088c`. Hosted Linux line coverage is
93.02 percent for the workspace and 94.36 percent for the trust kernel. The
then-current platform mutation scopes report 970 Linux candidates, 939 Windows
candidates across two required shards, and 47 macOS candidates, with no miss or
timeout. The infrastructure validator reports no recognized tool, compiler,
linker, process, or storage failure hidden as unviable. These scopes overlap and
are not claimed as a newly deduplicated cross-platform union.

The published beta.2 source `9cdaa3b` passed all required native CI jobs,
93.61 percent workspace and 93.00 percent trust-kernel line coverage, and all
14 mutation workers. The platform scopes contain 2,050 Linux, 2,248 Windows,
and 99 macOS candidates with zero missed or timed-out mutants. They overlap
and are not a unique cross-platform count. Exact runs and per-shard outcomes
are recorded in the [publication evidence](evidence/beta2-publication-2026-10-11.md).

The alpha.2 recovery expansion enumerated 1,650 Linux-filtered, 1,606
Windows-filtered, and 47 macOS-specific candidates. Failed exact-head run
[32612492063](https://github.com/blisspixel/noter/actions/runs/32612492063)
is retained as historical negative evidence: the former single Linux job and two Windows
jobs exceeded 90 minutes, and their partial reports exposed genuine recovery
proof gaps. The repair removes mutable-progress timeout shapes, adds exact
parser, identity, lease, quarantine, and omission assertions, and partitions
Linux three ways and Windows six ways behind one fail-closed `mutation-gate`.
The configured source and filter scope is not narrowed; structural repairs
remove mutation sites rather than excluding them.

Intermediate exact-head run
[32641128954](https://github.com/blisspixel/noter/actions/runs/32641128954)
then passed all ordinary Windows, Linux, and macOS suites, both coverage gates,
the corrected macOS campaign, and Linux shard 1. Linux shards 0 and 2 exposed
one missing start-side CRLF boundary assertion, one missing real-file
lease-fact assertion, and cfg-inactive Windows helpers selected under generic
names. Commit `cc7c8ca` adds both behavioral proofs and names the Unix and
Windows helpers explicitly so each platform campaign owns only code it can
execute. The settled implementation later passed the complete protected-main
CI and mutation gate at exact tag commit `dbb419f` in
[run 33251845950](https://github.com/blisspixel/noter/actions/runs/33251845950)
before publication.

Commit `c56d3fd` also makes the Windows benchmark harness retry a transiently
partial Job Object identifier snapshot under its existing absolute cleanup
deadline while invalid or oversized counts still fail closed. Exact security
scan `8d960079-7db3-47eb-87f0-2b4fedc83845` then found one low-severity raw
terminal-control path in repository link diagnostics. Commits `fd28af8` and
`27b9fe7` close the complete representation family at the stderr boundary,
including Unicode line and paragraph separators. Descendant closure scans
`37f04fa4-8385-4e1c-98f1-0151e839db1c` and
`8e0162d9-f6c1-4140-84f9-19f90a026317` have complete coverage and zero
findings.

The schema-v2 reproducible benchmark harness is implemented at commit
`580f164`. A 30-sample Windows reference from that clean detached commit records
all raw latency and peak-working-set samples, the exact deterministic corpus,
release binary size and hash, and a four-target dependency summary. Its
self-reported local provenance and complete limitations are recorded in
[M1_BASELINE_EVIDENCE.md](M1_BASELINE_EVIDENCE.md). Exact-head hosted validation
and the remaining platform fixtures remain open.

A 2026-07-31 local fixture record against source bytes later committed
unchanged as `65ac25f` now covers native NTFS replacement, new-file privacy,
and read-only failure; native WSL2 ext4
replacement and metadata retention; and the Windows-to-WSL UNC boundary. The
bridge exposed a broader-than-owner Linux mode, and the repaired source now
fails closed before writing document bytes when the requested Windows owner and
DACL cannot be verified. [M1_FILESYSTEM_EVIDENCE.md](M1_FILESYSTEM_EVIDENCE.md)
records exact checksums, classifications, provenance, and limitations. Native
macOS, SMB, cloud-synchronized, removable, weak-filesystem, second-identity,
and crash-persistence fixtures remain open.

Exact clean-detached mutation validation at `994e0a3` closes three token-length
boundary survivors exposed by the first focused private-security campaign. The
settled campaign catches all 20 candidates with no unviable, missed, or timed-
out result, and its infrastructure validator passes. The
[machine-readable record](evidence/m1-windows-private-security-mutation-2026-07-31.json)
binds the commands, source trees, candidate set, equivalence exclusion,
outcomes, and local artifact hashes. That `994e0a3` checkpoint passes 425
Windows-local workspace tests with 93.49 percent whole-workspace, 95.23 percent
trust-kernel, and 92.14 percent platform-adapter line coverage.

Current detailed evidence and known gaps are maintained in:

- [M1_SECURITY_REVIEW.md](M1_SECURITY_REVIEW.md)
- [M1_MUTATION_EVIDENCE.md](M1_MUTATION_EVIDENCE.md)
- [M1_BASELINE_EVIDENCE.md](M1_BASELINE_EVIDENCE.md)
- [M1_FILESYSTEM_EVIDENCE.md](M1_FILESYSTEM_EVIDENCE.md)
- [BASELINE.md](BASELINE.md)
- [adr/0003-durable-replacement.md](adr/0003-durable-replacement.md)

### Exit criteria

- Exact-commit Windows, macOS, and Linux CI is green.
- Strict lint, rustdoc, dependency audit, tests, and required coverage pass.
- The complete supported-platform mutation union has no unexplained miss,
  timeout, infrastructure misclassification, or scope gap.
- Native metadata and replacement fixtures pass on the supported local
  filesystems.
- Network, cloud, removable, and weaker-filesystem behavior is measured and
  reported without overstating durability.
- Reproducible latency, memory, binary-size, and dependency baselines exist.
- Security review and public documentation match the verified commit.

## M2: Usable Prototype Shell

**Outcome:** the prototype is visually usable and truthful while deeper editor
work continues.

### Scope

- System, Light, Dark, Green Screen, and Amber Screen themes with a persisted
  override;
- a fail-closed declarative theme extension boundary;
- a readable classic-notepad layout with deliberate typography and spacing;
- working Help > About Noter and Help > Check for Updates actions;
- clear pre-release update status when no release is available;
- initial source-install helpers for Windows, macOS, and Linux;
- menus that execute, explain why they are disabled, or stay absent;
- platform-correct shortcuts and focus behavior for implemented commands; and
- semantic UI tests for every visible action in this milestone.

The update action must follow [INSTALLATION.md](INSTALLATION.md). It cannot imply
that a release exists when the repository has no published artifact.

### Current state

System, Light, Dark, Green Screen, and Amber Screen themes, working About and
update-status dialogs, source install helpers, a responsive upper-right Mode
control and Theme menu, a contextual Markdown document bar, a bundled variable
document typeface, and a deterministic five-capture native README set are
implemented locally. That set pairs the same Light document in Text and
Markdown modes and gives Dark, Green Screen, and Amber Screen their own Markdown
evidence. Specialty palettes have deterministic enhanced-contrast checks.
Standard Light and Dark error text now uses palette-owned colors with automated
4.5:1 checks against the actual panel and window surfaces. File command state
also reflects document state: Reload is unavailable for an untitled document.
Built-in palette extension is data-driven and invalid palettes fail closed to
Dark. The safe custom-theme contract is documented;
runtime theme-file loading, persistence, and error UX remain open work.
An adversarial first-contact playtest of the installed
`0.1.0-alpha.1` product closed three prototype-shell defects. An idle window
held a full CPU core because the window title was resent as a viewport command
every frame and every viewport command requests a repaint; the title is now sent
only on change, and a dirty document books its own repaint from the recovery
schedule so sleeping cannot lengthen the recovery-point objective. A local
Windows release measurement fell from 100.2 percent of one core to 0.42 percent
over 15 idle seconds, with the working set down from 87.2 MiB to 67.2 MiB; the
same measurement on macOS and Linux remains open. A startup document path that
is missing, a directory, or unreadable now fails closed with one line on
standard error and exit 2, matching the existing invalid-option contract, while
content failures still report in the window because they also arrive from the
Open dialog and desktop file associations. `noter update` names its window
`Update status - Noter` while that status shows, and `noter update --help`
prints usage instead of an error.
Hinting, subpixel positioning, real heading and emphasis weights, and
theme-correct text coverage transfer are verified explicitly rather than
assumed from toolkit defaults. Amber Screen and Green Screen palettes now
explicitly define their text cursor stroke color to match the theme phosphor
foreground rather than inheriting the stock dark-mode blue-white line.
Platform desktop integration gaps (Win32 title bar dark mode synchronization,
Per-Monitor v2 DPI application manifest, and standard
macOS shortcuts including Cmd+Q, Cmd+W, and Cmd+,) are tracked for full desktop
parity. Linux `app_id` metadata (`noter`), desktop launcher packaging
(`packaging/linux/noter.desktop.in` and icon installed by `install.sh`),
freedesktop session text-scale tracking, Omarchy palette integration under the
System theme, and non-blocking portal file-dialog classification are implemented
in tree. The early source-backed Markdown slice is visible for product evaluation
but remains governed by M6. A disposable Windows PowerShell source install is
recorded in [M2_INSTALLED_EVIDENCE.md](M2_INSTALLED_EVIDENCE.md). M2 still needs
installed GUI semantic automation, cross-platform visual and persistence
evidence, and disposable clean-user packaged-installer tests before verification.

### Exit criteria

- Theme behavior passes visual, high-contrast, persistence, and system-change
  tests on all target platforms.
- Declarative custom-theme rejection passes malformed-data and external-access
  tests.
- About and update actions are verified through semantic UI automation and the
  installed application, not only state-unit tests.
- Source install helpers are idempotent, path-safe, and tested in disposable
  standard-user environments.
- An idle window's processor and memory cost is measured on every supported
  platform, not only Windows.
- The public README remains concise and truthful.

## M3: Editing Transactions and Text Commands

**Outcome:** every edit is a reversible, revision-aware transaction with
predictable classic editor behavior.

### Scope

- a single `EditTransaction` model for typing, deletion, paste, replace,
  formatting, and EOL conversion;
- bounded undo and redo with explicit coalescing rules;
- Unicode navigation, selection, clipboard, and word-boundary behavior;
- Find, Find Next, Find Previous, Replace, and Replace All;
- Go To Line, Select All, word wrap, and zoom;
- revision-safe background work; and
- status-bar position, selection, encoding, line-ending, and modified state.

### Exit criteria

- Property and model tests prove transaction inverses and coalescing boundaries.
- Keyboard behavior is tested on Windows, macOS, and Linux.
- Long operations cannot apply stale results.
- Memory use remains bounded under long editing sessions.

### Current state

The first M3 foundation is implemented. `Document` accepts one atomic,
revision-checked `EditTransaction` authority with ordered UTF-8 byte ranges,
exact expected removals, exact inverses, directional before and after
selections, origin, and adapter-supplied monotonic time. Text Mode, direct
Markdown edits, and Markdown formatting actions route through that authority.
Undo and Redo are available from the Edit menu and platform keyboard paths.
History is bounded to 1,024 transactions and 32 MiB of retained source by
default, clears stale branches defensively, and restores saved-content identity
without reusing revisions.

Direct edits now carry conservative Insert, Backspace, Delete, Replace
Selection, Paste, Formatting, Replace, conversion, or programmatic intent.
Adjacent typing, Backspace, and forward Delete coalesce independently inside a
750 millisecond and 16 KiB boundary; time regression, selection movement,
origin change, intent change, non-adjacency, paste, formatting, and resource
ceilings end the group. Text and Markdown adapters identify paste explicitly.

A non-modal Find and Replace bar now provides bounded literal queries, Unicode
case matching, next and previous navigation, wrap reporting, match counts, and
explicit selection or whole-document Replace All scope. Query and replacement
input payloads are bounded before focused widgets process text, paste, or IME
commits, and an exact mutation-boundary byte ceiling covers Enter, Tab,
selection changes, and replacements.
Terminal Find Next streams UTF-8 rope chunks through bounded windows,
preserving simple case folding and global non-overlap across chunks.
Totals still require a synchronous full scan. Desktop migration, asynchronous
counts and whole-word semantics remain open under #142.

Desktop search caches are revision-keyed and retain counts rather than a document-sized
match vector. Replacement calculates its BOM-aware bounded result before
allocation and enters shared Undo as one explicit Replace transaction. Find
field Undo remains local, and closing the bar restores immediate document input.
The status bar reports modified state, one-based logical line and Unicode-scalar
column, and selection size from a revision-and-selection keyed cache.

Text and Markdown modes now include Select All. A valid directional selection
can move from Text Mode into one contiguous source-backed Markdown edit region
across parsed blocks without changing UTF-8 bytes or native and mixed line
endings. Text Mode includes validated allocation-free Go To Line across LF,
CRLF, CR, and mixed files plus persistent word wrap. Go To Line input is
bounded before widget processing. Document-only zoom is available in both modes
from 50 to 300 percent through keyboard, menu, and supported pointer gestures
without scaling application controls or changing source bytes. At the 420-pixel
minimum width, a compact More menu keeps Edit, View, and Help commands pointer
reachable. Markdown Mode now uses the complete continuous borderless canvas
with only the ordinary editor inset, deliberate vertical rhythm, and a
document-bar zoom cluster wired to the same bounded state. The live percentage
accepts vertical pointer-wheel zoom and remains a click target for reset.
Formatted content remains wrapped by design. Cross-block pointer dragging in
inactive Markdown content now preserves source direction and exact UTF-8
boundaries, retains native cross-label feedback, and performs bounded edge
autoscroll before activating one contiguous source-backed edit range. The
shared Edit-menu Cut / Copy / Paste path is implemented. Pure caret navigation,
a long-session history bound fixture, and platform keyboard policy for word /
Home-End / document gestures in Text Mode and the Markdown active block are
implemented. Cross-platform manual evidence remains open.

Escape now commits same-frame Markdown input before leaving the active range
and carries the final directional source selection into shared history. Go To
Line discards its document-specific input and focus state when a document is
replaced or the application leaves Text Mode.

Deterministic 512-case properties cover single replacements, ordered disjoint
multi-edit transactions, arbitrary edit sequences, literal search, and
lifecycle decisions against independent reference models. The
[exact-commit M3 editing record](M3_EDITING_EVIDENCE.md) reports 256 generated
mutations: 216 caught, 40 compiler-unviable, zero missed, and zero timed out,
with no recognized infrastructure failure. This is focused Windows-local
evidence, not M3 completion. Revision-safe background indexing and
cross-platform manual evidence remain open.

## M4: Lifecycle, Recovery, and Conflicts

**Outcome:** within the supported storage contract, no destructive action or
crash silently discards acknowledged work.

### Scope

- one Save, Discard, and Cancel state machine for New, Open, Reload, Close, and
  Quit;
- private versioned recovery records with checksums and atomic manifests;
- startup recovery review, corrupt-record quarantine, and explicit cleanup;
- external change detection and conflict resolution;
- recent files with bounded, privacy-preserving storage; and
- multiple-instance behavior without a fragile global lock.

### Current state

Dirty New, Open, Reload, Quit, and native window-close requests now share one
pure `LifecycleState` reducer and one visible Save, Discard Changes, and Cancel
decision path. Explicit Prompting, Saving, and Closing phases bind every intent,
save completion, and close authorization to the exact document revision that
created it. Repeated requests cannot replace the active intent, and stale or
unsolicited completions cannot authorize destructive work. A cancelled, failed,
or still-interactive save preserves the document and returns to a safe explicit
decision. Indeterminate-save recovery guidance survives these decisions and
Cancel. Independent in-memory records retain every unresolved destination and
instruction instead of allowing a later Save As to replace earlier evidence.
In the window, an indeterminate outcome stops every Save and Save As before
destination work until the user explicitly reconciles each record. New, Open,
and notice dismissal never release the block. A confirmation removes one
record without writing or retrying. Each bounded record reserves its vector
slot, selected
destination, 1-KiB display label, and 4-KiB diagnostic before mutation; encoded
paths above 128 KiB are refused before save work, the ledger retains at most 16
records, and the scroll-bounded surfaces expose the destination plus an explicit
path-copy action. Non-Unicode paths use a labeled reversible hexadecimal
operating-system representation rather than lossy replacement text. The
confirmation repeats the diagnostic and path action; removing the last record
clears only its stale block error. Save availability is a constant-time
in-memory decision with no repaint-time filesystem inspection.

The TUI now retains the same bounded records and pauses every Save and Save As
after an uncertain outcome. `^R` opens each record's destination and retained
diagnostic. The user can request an exact path copy through terminal clipboard
support, then explicitly reconcile one record at a time without a write or
retry. The focused beta.2 [publication evidence](evidence/beta2-publication-2026-10-11.md)
records passing native pseudo-terminal and exact-head CI checks. That evidence
does not complete the separate M4-H1 native storage matrix.

Exhaustive transition tests and a fixed-seed 512-case command-sequence property
compare the reducer with an independent model. A pure external-change
classifier and conflict reducer now compare the trusted load or save baseline
with focus-regain and bounded
focused-timer inspections. Changed, deleted, special, and unreadable outcomes
prompt Reload Disk Version, Keep Editing, or Save As. Keep Editing never
rebaselines the expectation, so ordinary Save still fails closed through the
durable save protocol. Ordinary Save is paused only while the prompt is visible.
Pure recovery scheduling (2 s idle / 15 s max, epoch-correlated persist so
late writes cannot revive recovery after Save or Discard), versioned record
encode/validate with UTF-8 boundary selection checks, and owner-restricted
durable recovery storage within the alpha.2 state-root boundary (atomic
install/replace, quarantine with reported failures, full directory walk with a
32-offer cap) are implemented in the library.
Application wiring (startup offer UI, idle persist effects, state-directory
path resolution) and overwrite-with-second-confirm are implemented. The pure
schedule also reports the deadline of its next due persist, so an interface that
sleeps between frames still wakes to meet the recovery-point objective instead of
silently extending it to the next unrelated repaint. Durable recovery write and
`fsync` run on a dedicated `noter-recovery` worker rather than the render
thread; the UI only captures a revision snapshot and applies epoch-tagged
completions. A living window holds an exclusive lease on its instance for the
entire identity lifetime, including across Save, so another Noter process
cannot Restore or Discard that in-flight copy. Lease acquisition and probe
errors fail closed, and a crash releases the lease. Undo and Redo reschedule
the exact resulting recovery snapshot. Clean in-memory text becomes protected
unsaved state as soon as external divergence is detected, so native Close and
destructive commands cannot discard the last retained copy. Startup scans
are bounded by entry and aggregate-byte budgets, retain metadata and exact open
handles instead of document content, and use schema-v2 causal predecessor links
rather than wall time. Save deletes only owned keyed artifacts; Restore and
Discard authorize only records represented by revalidated handles and use the
platform-specific cleanup contract in DESIGN. A durable restore successor is
never rolled back because later cleanup failed. Command-line preflight now
rejects final links, reparse points, directories, FIFOs, and special files
without a potentially blocking following open. A live Windows GUI test
proved idle persistence, force-kill, startup Restore, exact recovered editor
text, and explicit-discard cleanup. Interactive non-Windows GUI recovery and
navigation were deferred from alpha.2; remaining beta.3/RC gates are assigned in
the focused readiness record.

### M4-H1: Recovery namespace binding

**Status:** Implemented in part; complete native evidence required before beta.3.
Beta.2 carries the implemented hardening within the existing supported local
storage boundary and does not claim M4-H1 verification.

Open or create the platform state root, recovery root, records directory, and
quarantine directory without following links. Verify stable directory identity,
owner or SID, mode, ACL or DACL, and supported local-filesystem semantics, then
retain directory handles for the session and route creation, scan, sync, rename,
quarantine, and cleanup through them. Reject an unsafe or unverifiable root
before writing recovery content.

The 2026-10-12 recovery-storage clarification in FR-062 also requires refusal
of known volatile Linux tmpfs, ramfs and hugetlbfs roots before recovery payload
writes. The classifier and active real tmpfs refusal fixture implement a
bounded #50 safety slice. Linux tests also cover redirected tmpfs targets and
permission preservation on refusal; complete native matrix verification remains open.
This does not claim power-loss durability or detection of
every volatile backing device; the full native storage matrix remains open.

The Unix namespace binding is in tree
([ADR-0004](adr/0004-unix-recovery-namespace.md)): a verified, held directory
chain from `/`, owner and mode checks, local file system classification, ACL
removal on macOS, handle-relative record, lease, and quarantine operations,
identity-checked retirement in a private directory, and native fixtures for
group and other write access, ancestor rebind, final-entry swaps, links, and
removal. Windows store entry operations now refuse paths outside the held
directories; routine opens, staged record creation, new-record installation
from the opened stage, and lease or quarantine creation use those handles.
Windows cleanup deletes an opened file after any required identity check, so a
rebound pathname cannot delete the replacement. Startup and owned-artifact
enumeration run through the held directory handle with their entry limits.
Windows child traversal and private directory creation now use the held parent
handle, so a changed drive-letter mapping cannot redirect their objects.
A native fixture remaps an unused drive letter after binding the parent and
confirms state and recovery creation, then record creation, exclusive
installation, directory sync, and enumeration, stay under the held directories.
Startup retains and reports an ambiguously named Windows entry without
aborting review of other valid records.
A native fixture confirms a reparse point at the private recovery child name
cannot redirect creation into its target.
Replacement stage, destination, and backup observations open relative to the
held records directory. The replacement path now moves the held predecessor to
a reserved backup, syncs, installs the held stage exclusively, syncs, verifies
both exact artifacts, deletes the opened backup, and syncs cleanup. A competing
canonical name blocks stage installation while preserving the stage, backup,
and competitor. Barrier failures retain available snapshots for startup review.
See [ADR-0005](adr/0005-windows-recovery-replacement.md).

The first Windows foundation validates the drive-rooted state path on fixed
NTFS and classifies each opened directory handle's backing device. A remote,
removable, portable, read-only, WebDAV, CSV, virtual, or non-disk device is
refused even if a drive-letter mapping changes after the path-based fixed-drive
check. It checks every bound state and recovery directory for registered
Windows Cloud Files sync roots before writing recovery bytes, rejects reparse
and cross-volume directory components, verifies stable preferred identities,
retains every traversed and recovery-directory handle without delete sharing,
rejects state DACLs that grant unprivileged mutation, and applies an exact
protected inheritable user-and-SYSTEM DACL to the owned
recovery subtree. Routine store entry opens, startup entry classification,
staged record creation, new-record installation from the opened stage, and
lease or quarantine creation are handle-relative and have native fixtures for
exclusive private creation, regular-file and directory classification, final
links, name replacement after open, and rejection of an unbound parent or
invalid stage destination before writing. Recovery record commits flush the
held records directory on Windows NTFS and surface a failed directory barrier.
Quarantine copy and source-cleanup barriers also flush the held directories.
An occupied per-source quarantine slot stops retries from accumulating copies
after a failed barrier while retaining the original for review. Existing-record
reconciliation binds the intended stage identity and bytes before its handle
closes, so a rebound stage cannot redefine the snapshot to commit.
Existing-record replacement has local native primitive and injected barrier
tests. Eight native Windows child-process fixtures additionally stop before and
after predecessor-backup, replacement-installation, cleanup, and first-record
installation directory barriers, then assert exact restart candidates and
unrelated-byte preservation. These establish named process-interruption cases,
not power-loss durability or the complete matrix; the
[M4 evidence inventory](M4_RECOVERY_EVIDENCE.md) records their scope.
Classification of other redirected or synchronized roots, the remaining
fault and race matrix, and exact-head hosted CI keep M4-H1 in progress.
Linux native CI additionally exercises two real unprivileged numeric identities
against newly private and previously shared recovery hierarchies, including
explicit and inherited named-user POSIX ACL grants, while staged
bytes and a live lease are held. The fixture proves actual access denial and
exact restart candidates, and retains identity, permission, and filesystem
receipts. Windows/macOS identity, ACL, real-root, and remaining race observations
still block the complete matrix; see the [fixture inventory](M4_RECOVERY_EVIDENCE.md).
Protected main moves new Windows recovery writes to the LocalAppData known
folder while eframe preferences remain under RoamingAppData. It opens an
existing legacy recovery root through the verified namespace, reviews both
roots, restores legacy offers by durably persisting a successor locally before
deleting the old record, and refuses recovery if the legacy root is invalid.
An interrupted schema-v2 transfer's older Roaming copy remains available for
explicit cleanup after its local successor is restored. Schema-v1 and
generation-gap Roaming records remain separate offers and are presented for
ordinary Restore / Later / Discard review after the restored local document
is saved without a durability warning; they are never classified as obsolete
from an ID link alone. GUI and terminal Save and Exit now pause for that review.
Focused dual-root tests, native Windows workspace tests, both coverage gates,
and the complete hosted mutation matrix passed on protected main at `cc32abe`
  in [run 36460432091](https://github.com/blisspixel/noter/actions/runs/36460432091).
This establishes automated evidence for the migration; the remaining native
environment and final-window fixture matrix still blocks M4-H1 verification. See
[ADR-0006](adr/0006-windows-local-recovery-root.md).

The Unix cleanup ADR was required either to provide a genuinely object-bound
retirement strategy or to retain and safely neutralize the exact opened object
instead of claiming atomic pathname unlink. ADR-0004 takes a third path and
records why: it claims no atomic unlink, and instead confines the check and the
`unlinkat` to a verified private directory, so only the same user's processes
can race them. Retaining and neutralizing was rejected because it leaves an
unbounded trail of artifacts and still ends in a name-based removal. Native
Windows, Linux, and macOS fixtures must
cover group or ACL sharing, ancestor rebind, commit and cleanup final-window
swaps, redirected roots, and explicit weak or remote filesystem rejection.
M4-H1 passes only when every supported platform either rejects the unsafe root
before writing recovery bytes or passes the applicable adversarial fixtures.

### Exit criteria

- State-machine and crash-fault tests cover every destructive intent and save
  outcome.
- Recovery meets the documented recovery-point objective.
- Recovery never writes the original file without an explicit Save.
- Cross-instance and external-change scenarios preserve every recoverable
  revision within the supported storage contract.

## M5: Production Editor, Accessibility, and Performance

**Outcome:** the editor engine meets the responsiveness, IME, accessibility, and
large-file requirements needed by both text and native Markdown editing.

### Scope

- retain the framework editor only if it meets the measured requirements;
- otherwise introduce a rope-backed editor behind a time-boxed feasibility gate;
- incremental layout, hit testing, selection, scrolling, and bounded caches;
- viewport-only line virtualization with line-level LRU Galley caching;
- migration from legacy OpenGL (`glow`) to `wgpu` for native Metal 120Hz ProMotion,
  DX12 low-latency waitable swapchains, and Vulkan presentation;
- IME pre-edit and candidate-window placement;
- accessibility semantics and editable-text actions;
- native shaping and fallback, stable font metrics, theme-correct coverage
  transfer, hinting, and subpixel positioning validated across display scales;
- high-DPI, high-contrast, bidirectional text, combining marks, and emoji;
- an optional local OS-native spell-check adapter (Windows `ISpellCheckerFactory`,
  macOS `NSSpellChecker`, Linux `libenchant-2`) with explicit language and enablement,
  no document upload, no background network access, and zero bundled dictionary bloat; and
- reproducible cold-start, typing, scrolling, search, memory, and size
  benchmarks.

### Current state

The trust-kernel loader remains bounded at 64 MiB, but the current egui editor
mirrors the complete document as a `String`. Each keystroke now compares that
mirror with the rope chunk by chunk in fast block comparisons, applies the one
changed range, updates the line-ending profile from the changed bytes (a
document whose two most common conventions tie still rescans to break the tie),
and hashes content for the dirty flag only when its length matches the saved
length. `cargo bench --bench edit_latency` measured the median rope-diff and
transaction-application cost at 0.09 ms for 1 MiB, 1.0 ms for 8 MiB, and 6.9 ms for
50 MiB on the Linux development container, where the previous path, which
copied the rope, compared character by character, rescanned line endings, and
rehashed the document, measured about 30 ms at 8 MiB. Those historical core
measurements exclude mirror mutation, history, projection, layout, and native
presentation. The current-adapter runner below measures a separate CPU-side
subset. A local Windows measurement found a 665.3 MiB process peak when
a 64 MiB file reached that widget path. The current interface therefore refuses
files above 8 MiB before creating the mirror, preserves the open document, and
explains the limit. The same 64 MiB run then peaked at 196 MiB without entering
the editor. This is defensive containment, not M5 completion; the release still
requires a measured 50 MiB editable path. The current bundled Inter
configuration retains egui's complete default fallback chain (covering Latin,
Greek, and Cyrillic since egui 0.38 removed its bundled monochrome emoji fonts)
and adds local system fonts as lowest-priority fallbacks when text needs a
script or emoji those fonts lack, so CJK, Arabic, Hebrew, Indic, Thai, emoji,
and other text draw from installed system fonts instead of replacement boxes.
egui shapes each font run, but mixed-direction lines are not yet reordered by
the Unicode bidirectional algorithm; that stays part of the text-engine gate
below. Color emoji rendering is not yet accepted as final cross-platform
appearance evidence. The status bar now renders after the editor and has a
same-frame caret-coordinate test. No spell-check provider is implemented.

The [2026-10-12 CPU baseline](M5_EDITOR_EVIDENCE.md#recorded-windows-baseline)
records eight current-adapter cases with all raw samples. At 8 MiB, active
AccessKit emits 139,273 nodes per edit, with 674-798 ms p95 CPU-side elapsed
work on the identified Windows host. This is not input-to-presented-paint
latency or native accessibility acceptance. Current source also reproduces
RTL TextRun duplication with identified local Arial: 52 source-projection
characters become 59 accessible characters. [#60](https://github.com/blisspixel/noter/issues/60)
remains open; the active bundled-font checks, explicitly invoked local-font
negative fixture, and native AT-SPI report are distinct evidence.

Research completed on 2026-08-23 makes the next decision narrower. The current
egui `TextEdit` remains the correctness adapter, but stock egui 0.35 with
AccessKit 0.24 is a provisional no-go for the 50 MiB production path. It shapes
and exposes complete wrapped content, rebuilds the enabled accessibility tree,
uses visual-row-derived text-run identities, and does not route every offscreen
text-run action back to the outer editor. Viewport-only semantics are not an
acceptable workaround because native text providers must expose and navigate
the complete document.

The research is anchored in the tagged
[egui 0.35 text-accessibility implementation](https://github.com/emilk/egui/blob/0.35.0/crates/egui/src/text_selection/accesskit_text.rs),
the [AccessKit architecture](https://github.com/AccessKit/accesskit), and the
native text-provider contracts for
[Windows UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-implementingtextandtextrange),
[macOS accessibility](https://developer.apple.com/documentation/AppKit/NSAccessibilityProtocol),
and [AT-SPI](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/iface.Text.html).

The first candidate is therefore a rope-authoritative editor with a
backend-neutral visible-layout adapter and `wgpu` rendering. Parley is the
first shaping candidate; `cosmic-text` is the fallback candidate. Neither is
accepted by research alone. The gate must prove shaping, bidi, hit testing, IME,
retained accessibility, and the published performance budgets in the actual
application.

### One-week feasibility gate

The [frozen corpus and measurement protocol](M5_EDITOR_EVIDENCE.md) provide the
gate's inputs and an initial current-adapter CPU diagnostic subset. Renderer
acceptance, complete measured budgets, and native input/accessibility outcomes
remain open.

The test-only current-adapter CPU runner now exercises the actual bounded Text
Mode widget, projection, transaction, history, and recovery scheduling. It
records raw idle/edit samples and AccessKit update sizes on the frozen 1/8 MiB
inputs with wrap and accessibility independently enabled or disabled. This
headless subset does not establish native input-to-paint, memory, IME, or
screen-reader results; the complete feasibility gate remains open.

1. **Day 1, baseline and corpora:** freeze 1 MiB and 50 MiB representative,
   many-short-line, pathological-long-line, mixed-EOL, Unicode, bidi, and
   Markdown corpora. Measure the current adapter with platform accessibility
   inactive and active, including node count, allocation, frame time, and
   offscreen navigation failures.
2. **Day 2, semantic core:** make a rope the sole complete-text authority in the
   slice; add typed byte, character, line, UTF-16, and visual-row positions;
   maintain exact line-ending and hard-line indexes; and differentially test
   edits, directional selection, Unicode boundaries, and source-to-accessible
   position mapping against the existing transaction model.
3. **Day 3, bounded layout and accessibility:** lay out only visible rows plus
   bounded overscan, route work through one latest-wins revision-tagged worker,
   and prototype a retained AccessKit editor subtree with stable run identities,
   full-document semantic text, visible-only geometry, set-selection,
   replace-selection, focus, and child-run scroll-into-view actions.
4. **Day 4, native input:** run NVDA, VoiceOver, and Orca smoke matrices plus one
   real CJK IME. Cover dead keys, emoji, combining marks, mixed bidi, wrapped and
   unwrapped text, 125 to 200 percent scaling, selection events, read-all, and
   offscreen range selection that visibly reveals the same text.
5. **Day 5, adversarial measurement and decision:** run at least 30 release-build
   samples where a percentile is claimed, record complete corpus and hardware
   details, and record an accepted, conditional, or rejected editor decision in
   a new ADR with a bounded next implementation. ADR-0004 already records the
   separate Unix recovery namespace decision.

### Gate decision

- **Go:** every correctness, native accessibility, IME, and performance gate
  passes. In particular, no ordinary frame copies or reshapes the complete
  document; 50 MiB reaches its first editable frame at p95 at most 2 seconds;
  input reaches paint at p95 at most 16.7 ms and p99 at most 33 ms; warm scroll
  is p99 at most 16.7 ms; first literal search is p95 at most 800 ms; RSS is at
  most 350 MiB; and an offscreen native text range can be selected and revealed.
- **Conditional go:** the same user-visible gates pass, but a small isolated
  upstream-quality egui or AccessKit extension is required. The decision record
  must bound maintenance and name the upstream path.
- **No-go:** success requires viewport-only accessibility, complete tree or
  document reconstruction per frame, omitted bidi or IME behavior, weakened
  budgets, or separate handwritten native editor semantics per platform. Stop
  M6 surface expansion and evaluate another GUI or text stack explicitly.

### Exit criteria

- Performance budgets in [REQUIREMENTS.md](REQUIREMENTS.md) pass on named
  reference systems.
- NVDA, VoiceOver, Orca, CJK IME, dead-key, emoji, high-DPI, and keyboard-only
  matrices pass.
- Any custom editor has differential tests against the reference transaction
  model and no accessibility regression.

## M6: Native Markdown Editor and Quality Engine

**Outcome:** Markdown files can be read and edited in Markdown Mode as native
formatted content while remaining ordinary, inspectable Markdown source.
Diagnostics and explicit formatting help produce portable, consistent files
without hidden rewrites.

### Scope

- Text Mode for exact source and Markdown Mode for directly editable formatted
  content as the required editing surfaces;
- direct editing of supported formatted blocks and inline constructs;
- minimal deterministic mapping from Markdown Mode operations to source
  transactions;
- accessible formatting toolbar, menus, and keyboard commands;
- CommonMark plus a ratified GitHub Flavored Markdown subset;
- stable-ID diagnostics with conservative safe fixes;
- deterministic, idempotent Format Document with a diff and supported
  semantic-equivalence check;
- restricted native rendering with inert HTML and no remote fetches;
- revision-tagged incremental parsing, diagnostics, rendering, and scroll maps;
  and
- bounded behavior for malformed, adversarial, and large Markdown files.

The normative interaction, source-preservation, formatting, privacy, and
completion contract is [MARKDOWN.md](MARKDOWN.md).

### Current state

The current vertical slice builds a borderless native layout before shaping,
uses real body, heading, and strong-emphasis weights in inactive and active
content, activates one source range for direct editing without exposing
supported delimiters, and maps one paragraph-style selector with Paragraph and
all six ATX heading levels, plus six formatting actions, back to ordinary
Markdown source. Paragraph and heading choices are exact idempotent styles;
the remaining actions are selection-aware toggles. Paragraph styles use
parser-verified top-level blocks and fail closed for code, setext headings,
nested blocks, unsupported structures, and paragraph content that cannot round
trip through ATX syntax byte-exact, including ambiguous leading whitespace and
trailing closing-style hashes. Controls avoid invented link text and targets,
expose accessible current or pressed state, and provide focused
keyboard paths for Bold, Italic, and Link. The permanent non-modal formatting
bar has no Done state; Escape returns a focused active range to rendered form
after synchronizing its pending edit. Click-and-drag selection maps
rendered characters to complete source spans, including hidden delimiters,
escapes, and supported character
references; synthesis without a safe mapping falls back to visible source. A
Text Mode selection may span parsed blocks and restores as one contiguous
source-backed active region with its direction and line endings intact. Select
All uses the same path in either view. Primary-pointer dragging now spans
separate inactive blocks in either direction, maps through exact source spans,
autoscrolls at a time-based bounded edge speed, preserves normal touch release,
and cancels on Escape, unreleased pointer loss, or focus loss without changing
bytes. Cancel collapses to the drag-origin caret so lagged application selection
cannot keep an aborted multi-block range. Dirty drafts commit before selection
restore so toolbar formatting and unfinished typing are not discarded. A link target is revealed while it is edited and hidden again after the
caret leaves it. Text Mode always exposes exact source. Shared bounded Undo and
Redo use the deterministic intent and coalescing policy. Continuous
whole-document editing, complete complex-block layout, full syntax conformance,
accessibility, asynchronous parsing, and full quality-engine conformance
remain open. Bounded synchronous diagnostics and explicit Format Markdown
with preview and Undo shipped in beta.2.4.
[Sparse formatting measurements](evidence/sparse-format-2026-12-26.md)
cover #163 within the existing 1 MiB quality limit. Sparse transactions
preserve the same verified candidate, preview and single Undo command.

The terminal scope for [#144](https://github.com/blisspixel/noter/issues/144)
includes on-demand diagnostics, jump, single fixes and explicit Format
review within the same quality limits. Continuous Markdown and the native
editor decision remain separate gates.

To achieve rich-editor fluidity while preserving exact source files, M6 adopts
two key architectural models:
1. Caret-aware delimiter unfurl: delimiters (such as `**` or `` ` ``) are
   concealed when the caret is elsewhere, but unfurl with muted syntax coloring
   when the caret enters the span, eliminating 0.1px transparent ghost stops
   and click targeting ambiguities.
2. Sticky formatting state (`ActiveFormattingState`): toggling bold, italic,
   or code with an empty selection sets in-memory formatting intent without
   writing empty marker pairs (`****`) to the buffer. Syntax is synthesized upon
   first printable character insertion and carries cleanly across Enter and
   newlines.

The current synchronous formatted slice enforces explicit source-byte, line,
line-length, block-count, block-span, and parser-event ceilings. Over-budget
Markdown files stay unchanged in Text Mode when they remain within the current
8 MiB interactive-file ceiling; larger files are refused without replacing the
open document. Diagnostic counts are cached by document generation and
revision. M5 and M6 still own incremental parsing, virtualized layout, and the
measured final limits.

### Exit criteria

- Conformance fixtures pass for every supported syntax feature.
- Switching modes without edits preserves bytes exactly.
- Markdown Mode operations are minimal, reversible, and preserve unsupported
  source.
- Formatter output is idempotent and equivalent under the supported parser
  model.
- Parser failure always leaves Text Mode accessible and saveable.
- Accessibility, IME, themes, keyboard use, and performance pass in every view.
- Runtime inspection proves no HTML execution or remote content access.

## M7: Distribution, Updates, and Terminal TUI Mode

**Outcome:** Noter installs, updates, runs, and uninstalls predictably on clean
supported systems, with verifiable artifacts, standalone binary scripts, and a
first-class Terminal User Interface (TUI).

### Scope

- reproducible cargo-dist archives and platform packages;
- standalone binary download scripts (`install.sh` and `install.ps1`) fetching
  verified GitHub Release assets with zero build dependencies;
- `noter update` and Help > Check for Updates backed by one manifest policy,
  supporting direct in-place updates with Windows detached-helper process swapping;
- native Terminal User Interface (TUI) mode (`noter --tui`) with shared core
  policy, dual modern/Nano shortcuts, mouse support, host-terminal color, and
  headless auto-detection;
- per-user installation without elevation by default;
- package-manager ownership and update behavior;
- checksums, SBOM, build provenance, and signing where credentials exist;
- parity-verified consolidation of release-critical Python automation into a
  Rust `xtask`, beginning with validators and generators and retaining mature
  platform benchmark tooling until a Rust replacement is demonstrably simpler;
- clean-machine install, upgrade, rollback, portable-use, and uninstall tests;
- complete user, troubleshooting, privacy, stewardship, and release notes; and
- a minimum 14-day release-candidate dogfood period on multiple platforms.

See [INSTALLATION.md](INSTALLATION.md) for the normative installer and updater
contract.

### Current state

The source installers already build the locked checkout and verify the installed
CLI contract on Windows, macOS, and Linux. Standalone binary installer scripts
(`install.sh` and `install.ps1`) fetching GitHub release archives and
verifying SHA-256 digests provide a fast, build-tool-free installation path.
The TUI uses Noter's platform terminal adapter and shares the document trust
kernel with the GUI. Both interfaces ship in the same binary. Cargo has no
separate `gui` or `tui` feature and no measured minimal-binary size claim.
The [terminal output comparison](evidence/terminal-output-2026-12-26.md)
records the #155 row redraw experiment. Synchronized output and terminal
width probes remain undecided.
A pinned cargo-dist plan produces four target archives, PowerShell and
POSIX installers, Homebrew and MSI packaging, checksums, four target-specific
CycloneDX 1.5 SBOMs, and GitHub attestations. The SBOMs are declared cargo-dist
artifacts, so the generated release manifest names the same four files that the
workflow builds and publishes. Every binary package includes the generated
third-party dependency inventory and bundled-font license. Publication is
restricted to a prerelease tag on the protected `main` tip, rechecks that tip
immediately before atomic tag creation, and remains an explicit human decision.
Native signing, clean-machine artifact tests, updater authentication, platform
evidence, and the required dogfood period remain open.

The static musl target is deferred until the release inventory can account for
its non-Cargo runtime and ship the corresponding notices and SBOM evidence.

### Exit criteria

- Every first-release requirement has traceable evidence on the exact release
  commit.
- Windows, macOS Intel and Apple Silicon, X11, and Wayland matrices pass.
- Install, same-version reinstall, upgrade, failure rollback, and uninstall pass
  as a standard user.
- Published artifacts match the manifest, checksums, SBOM, and provenance.
- No critical or high data-safety or security issue is open.
- Two people, including one non-primary developer and one non-Windows user, use
  the candidate for at least 14 days without data loss.

## Open issue review (2026-12-27)

1. **Restore passing checks.** PRs #172 and #173 fail the advisory audit.
   [RUSTSEC-2026-0724](https://github.com/RustSec/advisory-db/blob/main/crates/zbus/RUSTSEC-2026-0724.md)
   requires zbus 6.9 or later. The Linux AccessKit adapter still requires
   5.19. Recheck [the adapter migration](https://github.com/AccessKit/accesskit/issues/881)
   when a compatible version ships. Confirm the old dependency is absent
   with `cargo tree -i zbus@5.19.0`, run audit and deny, and retest Linux
   accessibility before merging. Keep the security and accessibility gates.
2. **Recovery and Save (#50, #59).** The [fixture inventory](M4_RECOVERY_EVIDENCE.md)
   now includes redirected tmpfs and FUSE refusal plus six Unix process
   interruptions. Next verify the remaining native matrix, including real
   remote storage and synchronization providers.
   Keep process kills, simulated faults (#141), actual power loss (#154)
   and nonlocal volume tests (#151) separate. Preserve manual Unix cleanup
   until deletion can be tied to the verified file.
3. **Editor feasibility (#51).** Reproduce accessible duplication (#60)
   separately from caret and edit divergence (#69). Measure both alongside
   IME, scale and large-file behavior before selecting the editor. Evaluate
   #142 against the terminal implementation and PR #173 before adding more
   search machinery.
4. **After the editor decision.** Use the accepted source model for #52 and
   #54. Require full-parser equivalence before adopting incremental parsing
   (#143). Collect native packaging and dogfood evidence under #53.
   The research sweep (#150), editing proposals (#146), Focus (#112) and
   conflict comparison (#152) still require scope decisions. Linux socket
   checks (#153) and changed-row rendering (#155) cover only part of their
   proposals.

## Resumed backlog review (2026-11-03)

The published checkpoint remains beta.2.2. PR #86 integrated repository hygiene
and the scoped dependency-audit policy. Windows mutation testing is sixteen
complete partitions, with the same mutant scope and the same 90-minute ceiling.
That split is on main at `8d9fbb0`. Main push CI run
[41560720786](https://github.com/blisspixel/noter/actions/runs/41560720786)
completed with every required job successful. Path-launch recovery (#70)
followed at `3f157a1`. Long warnings (#68) are on main at `fbfc786`.

- Current-editor correctness remains first. A path launch that has a private
  recovery copy for that exact file shows a dismissible note and leaves the
  copy in place. The offer names the parent folder and the recorded time.
  Restore returns to an existing regular file and stays dirty until Save
  (#70). A long save or recovery warning wraps at word boundaries and keeps
  its dismiss control in view. A committed save that retains a sibling says
  the save happened and names the follow-up. Recovery that is off stays
  visible until dismissed, and the terminal review shows that reason again
  (#68). Visible RTL caret and hit-testing (#69) and accessible source
  mapping (#60) stay open.
- Landed on main in this review: terminal restore on `SIGTERM` (#72), the
  80-column shortcut bar and help overlay (#89, #74), a plain message for a
  missing display (#73), a failed save that names the folder (#75), terminal
  disk-change decisions (#71), installer guidance (#76), and concise CLI help
  (#81).
- The repository and CI pin the Rust toolchain in `rust-toolchain.toml` (1.101.0)
  and upgrade the desktop/font stack to `eframe` 0.38, `skrifa` 0.50, and `rfd`
  0.18 (#113, #117). Release Linux binaries stay on Ubuntu 22.04, so the
  published glibc floor remains 2.35. Daily grouped Dependabot updates and
  single-pass Linux coverage collection are in place (#116, #114).
- The terminal follows the host terminal's colors, ignores `--theme`, and
  honors a non-empty `NO_COLOR` (#80). The window defaults to Dark on a clean
  config, offers paired Dark/Light slots with Appearance (`System`, `Dark`,
  `Light`), supports declarative `<config dir>/noter/themes/<slug>.toml` files
  with `noter theme list` and `noter theme check FILE`, and keeps bright Green
  Screen and Amber Screen phosphor palettes (#78, #83).
- Status surfaces report word count (total and selection) via an idle-deferred
  tracker (#111), missing CLI startup paths print one-line creation guidance
  (#108), and `Help > Check for Updates...` plus `noter update --check` /
  `noter update --install` support explicit user-initiated GitHub release
  checks and SHA-256-verified installation with zero background network traffic
  (#115).
- A file-and-directory sync with no storage warning shows
  `Saved N B, synced to disk` and the locale short time for three seconds.
  Opening, reloading, or a new document clears it. A file-only sync, including
  a normal Windows save, does not (#82).
- M4-H1 (#50) still precedes the M5 decision (#51), continuous Markdown (#52),
  quality engine (#54), and RC platform/distribution/dogfood evidence (#53).
  Unix retained-file cleanup (#59) remains open.

## Immediate backlog (maps to version train)

The [2026-10-11 review and release readiness record](RELEASE_READINESS.md)
records the open issue audit, release CI evidence, research, and deferred
checkpoint decisions. Existing implementation is retained; missing evidence
is not counted as milestone completion.

The alpha.2 correctness work is complete and published. Beta.1 shipped as a
preview, and the approved focused beta.2 hardening checkpoint was published on
2026-10-11 with [verified artifacts](evidence/beta2-publication-2026-10-11.md).
The complete M4-H1 matrix remains the next safety prerequisite for expanding
supported environments; the M5 editor feasibility gate follows it in beta.3.

1. **Done:** Markdown keyboard navigation parity with Text Mode; pure word /
   Home-End / document policy and long-session history fixture.
2. **Done, partial evidence:** first-contact cost and command-line honesty from
   the installed-product playtest. Idle-cost measurement on macOS and Linux
   remains open.
3. **Partial evidence:** remaining M1 fixtures (macOS, SMB, cloud, removable,
   weak FS, second-identity, crash-persistence). Evidence:
   [M1_FILESYSTEM_EVIDENCE.md](M1_FILESYSTEM_EVIDENCE.md).
4. **Partial evidence:** disposable Windows source install and related unit
   paths. Evidence: [M2_INSTALLED_EVIDENCE.md](M2_INSTALLED_EVIDENCE.md).
   Interactive About GUI, theme GUI relaunch, and packaged installers remain.
5. **Done:** alpha.2 release evidence and publication.
   [ALPHA2_CORRECTNESS_MATRIX.md](ALPHA2_CORRECTNESS_MATRIX.md) stays paired
   with the immutable implementation commit, and `v0.1.0-alpha.2` was tagged at
   the protected-main head `dbb419f` after that exact commit passed CI.
6. **In progress, before `0.1.0-beta.3`:** complete M4-H1 verification.
   The Windows, Linux, and macOS namespace adapters and Unix cleanup contract
   are in tree. Exact-head CI and mutation results, redirected and synchronized
   root classification, and the remaining native final-window swap, fault, and
   weak or remote filesystem fixtures on all three platforms must be recorded
   in the platform matrix before this milestone is verified.
7. **Then, `0.1.0-beta.3`:** M5 editor feasibility gate (typography, IME,
   accessibility, display scale, 50 MiB path). Keep Markdown bounded until the
   production editor contract is stable. Beta.2 shipped the separately approved
   hardening checkpoint from a clean protected-main commit with its required
   CI, mutation, focused native matrix, and artifact evidence. The
   complete M4-H1 and M5 gates remain beta.3 blockers.
8. **Then `0.1.0-rc.1` / `0.1.0`:** M6 quality engine, M7 distribution, RC
   dogfood, public release.

### Completed foundations (historical)

- Settled 741-candidate supported-platform mutation union. Evidence: `97371d8`,
  [run 30221793209](https://github.com/blisspixel/noter/actions/runs/30221793209).
- Reproducible M1 benchmark harness and canonical 30-sample Windows reference.
  Evidence: [M1_BASELINE_EVIDENCE.md](M1_BASELINE_EVIDENCE.md).
- Native NTFS and WSL2 ext4 fixtures; Windows-to-WSL boundary fails closed.
  Evidence: [M1_FILESYSTEM_EVIDENCE.md](M1_FILESYSTEM_EVIDENCE.md).

This dependency order protects source fidelity and accessibility. It does not
reduce native Markdown to an optional side feature; Markdown is a required
outcome of the first public-quality release (`0.1.0`).
