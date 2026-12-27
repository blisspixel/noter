# Development Guide

This guide covers the common contributor workflow. The
[code quality standards](CODE-QUALITY-STANDARDS.md) remain the authoritative
merge contract, and [CI](../.github/workflows/ci.yml) is the exact cross-platform
gate.

## Prerequisites

- [Git](https://git-scm.com/)
- [Rust installed through rustup](https://rustup.rs/)
- Python 3.11 or newer for repository validation scripts
- Ruff for the Python validation scripts, using the version pinned in CI

Python is a maintainer-only automation dependency. The Noter application and
binary installers neither embed nor invoke Python. Release-critical validators
and generators are scheduled for parity-verified consolidation into a Rust
`xtask`; until each replacement is simpler and equally well tested, the current
scripts remain the authoritative repository checks.

The repository pins Rust in [`rust-toolchain.toml`](../rust-toolchain.toml).
Rustup selects and installs that toolchain when a Cargo command runs in the
checkout.

## Desktop code map

Start in `src/app.rs` for the frame loop and document lifecycle. The
`src/app/` modules own theme selection (`appearance.rs`), diagnostic and
format dialogs (`quality.rs`), and status caching and rendering (`status.rs`).
Markdown interaction and projection live in `src/markdown_ui.rs`. Source
transformations live in `src/markdown_ui/commands.rs`. Both adapters keep
their headless tests in the corresponding `tests.rs`. Run them with
`cargo test --locked --bin noter app::tests` and
`cargo test --locked --bin noter markdown_ui::tests`.

For #145, local Linux ARM64 incremental measurements compared the source
before (`5a65c9e`) and after (`9119cff`) the split. Warm the build with
`cargo test --locked --workspace --all-targets --all-features --no-run`.
Time six more runs per edit, alternating a changed literal and its original
value, and take the median of the last five. Adding an exclamation mark to
the clean Markdown status label took 6.98 s before and 6.84 s after.
Changing the Bold command marker from two stars to two underscores took
6.96 s before and 3.98 s after. These are local rebuild measurements only.
Restore both literals before running tests.

## Run from a checkout

```sh
git clone https://github.com/blisspixel/noter.git
cd noter
cargo run --locked --release
```

Use the source installer when testing the installed application rather than a
Cargo-launched process:

```powershell
.\scripts\install.ps1 -Check
.\scripts\install.ps1
```

```sh
sh scripts/install.sh --check
sh scripts/install.sh
```

Installer behavior and custom roots are documented in
[INSTALLATION.md](INSTALLATION.md).

## Local validation

Run the focused local gates before proposing a change:

Filesystem fixtures require a persistent, owner-controlled temporary root.
On Linux hosts whose default temporary directory is tmpfs, set `TMPDIR` to a
private directory on a persistent local filesystem before running Cargo tests.
The dedicated volatile-root regression separately requires the existing
`/dev/shm` mount to be tmpfs and verifies that precondition; it creates no mount
and does not skip an unavailable or incorrect fixture environment.

The examples use `python`. Use `python3` when that is the local Python 3 command.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-targets --all-features
ruff check scripts
ruff format --check scripts
python scripts/check_doc_links.py
python scripts/check_readme_assets.py
python scripts/check_release_config.py
python -m unittest discover -s scripts -p "test_*.py"
```

The terminal interface needs a real terminal for raw mode, paste, restoration,
and hangup recovery. On macOS or Linux, check a built binary with:

```sh
cargo build --locked
python3 scripts/check_tui_pty.py target/debug/noter
```

CI also runs rustdoc, dependency policy and advisory checks, enforced coverage,
native tests on Windows, macOS, and Linux, and the declared mutation scopes. A
local pass does not replace exact-commit CI evidence. Commands and thresholds
for the complete gate are maintained in
[CODE-QUALITY-STANDARDS.md](CODE-QUALITY-STANDARDS.md).

CI splits mutation testing across five Linux jobs and 24 Windows jobs. macOS
runs its scope in one job. Each job has a 90-minute limit, and every partition
must pass the mutation gate.

When the locked runtime dependency graph changes, install the cargo-about
version pinned in CI and regenerate the tracked notices with:

```sh
python scripts/generate_third_party_licenses.py
```

The generator consumes frozen cargo-about JSON, validates every component and
license mapping, and independently collects bounded legal files from locked
third-party package sources. Explicit license files, recognized legal-document
names, legal directories, and bundled font license sidecars are included;
conventional test, example, and benchmark trees and source-code lookalikes are
not inferred to be notices. Each
candidate must be a single-link regular file below a stable, non-reparse source
directory and is read through an identity-checked descriptor. The generator
preserves the union of selected license terms and packaged notices,
canonicalizes ordering and line endings, and replaces the inventory atomically.
This avoids making a cross-platform notice depend on the host that ran
cargo-about. Commit the regenerated inventory with the dependency change.

## README screenshots

The README shows Dark Markdown. The [theme gallery](THEMES.md#screenshots)
shows the other three views. The tracked screenshots come from the native renderer and the
non-sensitive demo file at [`assets/noter-demo.md`](assets/noter-demo.md). The
four-capture contract pairs the identical document in Light Text and Markdown
modes, then records Dark and Green Screen Markdown. The
approval covers the lockfile and native build inputs listed in `scripts/check_readme_assets.py`. Regenerate after dependency updates too.
Regenerate the complete set on Windows:

```powershell
python scripts\update_readme_screenshots.py
```

or on Linux under a virtual X display with Mesa, which renders at one device
pixel per point:

```sh
Xvfb :97 -screen 0 1600x1000x24 &
DISPLAY=:97 python3 scripts/update_readme_screenshots.py
```

Review all four images at full size before committing them. Confirm Text and
Markdown gutter parity, text alignment, focus and selection state, theme
contrast, demo content, dimensions, and the absence of private data.

After review,
copy the reported input hash to `EXPECTED_SCREENSHOT_SOURCE_SHA256` in
`scripts/check_readme_assets.py` and any changed PNG hashes to
`EXPECTED_SHA256`. Even if every PNG is identical, a lockfile or toolchain
change requires the new input hash. Run
`python scripts/check_readme_assets.py` to verify the approvals. The manual
release expectations are in
[manual-test-matrix.md](manual-test-matrix.md).

Builds with `screenshot-qa` also honor
`NOTER_SCREENSHOT_QA_STATE_DIRECTORY` as an isolated state root for live crash
recovery exercises. Production builds ignore that environment variable. Use a
new temporary directory for each exercise and remove it after the process is
closed and the evidence has been reviewed.

## Repository hygiene

- Keep application code in `src/` or the appropriate workspace crate.
- Keep user and engineering documentation in `docs/` unless the file is a
  conventional repository root document.
- Keep generated builds, logs, coverage, mutation output, and local working
  notes in their ignored directories.
- Do not commit documents, paths, logs, screenshots, or fixtures containing
  private user data.
- Do not advance a roadmap item without the evidence named by its exit criteria.
