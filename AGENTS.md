# Noter

Noter is a local, private, cross-platform editor for ordinary `.txt` and `.md`
files: a native egui desktop window plus a terminal mode (`noter --tui`), one
document per window. Its product promise is data safety and privacy first,
editing quality second, and features last. Do not add accounts, telemetry,
advertising, cloud document formats, background network access, plugin systems,
or bundled AI. Preserve ordinary text and Markdown source byte for byte:
Markdown Mode is a projection of source, never a second document model. Never
weaken data safety to simplify an interface. Scope changes need an explicit
product decision recorded in [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) and
[docs/ROADMAP.md](docs/ROADMAP.md) first. See [README.md](README.md) and
[docs/ROADMAP.md](docs/ROADMAP.md).

## Layout and seams

- `src/core/` is the UI-free trust kernel in the library crate. It owns the
  document (`ropey` rope), revisions, line endings, observation, conflict, save,
  recovery records, edit transactions, undo, search, navigation, lifecycle, and
  limits.
- `src/app.rs`, `src/markdown_ui.rs`, `src/bounded_text_input.rs`, and the other
  top-level `src/*.rs` UI files adapt user intent to the core without
  re-deciding trust-kernel policy.
- `src/tui/` is the terminal front end and must reach the same core seams as the
  GUI rather than growing parallel ones.
- `crates/noter-platform/` is the only home for operating-system primitives and
  `unsafe` code; the application crate forbids `unsafe`.
- Canonical paths: every text change is an `EditTransaction` (`src/core/edit.rs`)
  applied through `Document` with history in `core::undo::UndoHistory`; every
  save goes through `src/core/save.rs` and `src/core/fs_storage.rs` and surfaces
  Committed, Conflict, Not Committed, and Commit State Unknown distinctly (never
  write document bytes with `std::fs` directly); crash recovery goes through
  `src/crash_recovery.rs` and `src/core/recovery_store.rs`; Markdown structure
  comes solely from `pulldown-cmark`; untrusted text written to a terminal must
  escape C0, C1, bidi-control, and line-separator characters via a single shared
  helper.
- Sources of truth: source, tests, `Cargo.toml`, `Cargo.lock`, CI, and git
  history outrank prose. Confirm capabilities in code before relying on or
  repeating docs. Keep planned, implemented, tested, released, and verified
  distinct; a roadmap item is Verified only with same-commit evidence named by
  its exit criteria.
- Agent scratch directory: `.agent/` (gitignored). Never put secrets there, and
  promote anything durable into tracked docs, tests, or source.

<!-- agent-baseline v1. Shared across repositories. Edit the canonical copy, not this block. -->
## Working agreements

### Start tidy, stop tidy
Work here may come from several agent tools, and sessions can end partway through a task.
- **Check first.** Before new work, run `git fetch --prune`, then check `git worktree list`, local and remote branches, and open PRs. Finish, merge or park leftover work instead of starting a parallel attempt. Squash merges hide merged work from ancestry, so check PR state, not only `git branch --merged`.
- **Checkpoint and hand off.** Commit and push at meaningful checkpoints. Before stopping, leave a short handoff note in the PR or commit message saying what is done and what is next.
- **Keep the tree clean.** Fixtures, scratch scripts, logs and generated output go only in the designated test or temp locations or this repository's gitignored agent scratch directory. Remove scratch artifacts before finishing.
- **Leave no orphans.** Merge promptly, delete merged branches, and close finished PRs and issues. Remove a worktree or branch only once its work is merged or pushed, never with `--force`. Run `git worktree prune` for entries whose directories are gone.
- **Goal state.** One `main` with CI passing. Never leave `main` red or work stranded on a side branch.
- **Ask when unclear.** If it is unclear whether leftover work should be finished, kept or removed, stop and ask instead of guessing.

### Evidence over assertion
- Done means the repository's own checks pass on the exact revision and the evidence matches the claim: a test, a smoke run, a measurement. Say which commands ran and what they showed.
- The author of a change never certifies its own work. Tests you wrote or changed are judged by CI or an independent reviewer, not by your summary.
- Never weaken, skip or delete a check, test or lint rule to get green. Fix the root cause, or stop and report.

### Stay current
- Use the latest stable release of dependencies, toolchains, actions and base images. Pins and lockfiles exist for reproducibility and are bumped by automation; they are never a reason to stay on an old version.
- Never downgrade or pin back to make CI pass. A hold needs a reason, a linked upstream issue and an expiry date, and is tracked as debt.
- Fix security advisories by updating.

### Privacy, spend and CI
- Privacy first: no telemetry, analytics or phone-home code. Network calls only for the product's stated purpose.
- No paid service calls, cloud resources or new spend without the owner's explicit approval. Add a dependency only with a stated need.
- Private repositories run CI only on the self-hosted runners, with no hosted fallback. Public repositories never use self-hosted runners.
- Never cancel CI runs, and never set `cancel-in-progress: true`.

### Writing and attribution
- No AI or tool attribution anywhere: no `Co-authored-by` trailer naming a tool, model or bot, no "Generated with" lines, and no tool names as credit in commits, PRs, issues, release notes, comments or docs.
- No em dashes, en dashes or emoji in anything written to the repository or forge.
- Instruction files name no individuals. Say "the owner" or "the maintainer".
<!-- end agent-baseline v1 -->

## Verify

Toolchain: pinned in `rust-toolchain.toml`. Do not restate the version here.
The full merge contract lives in `docs/CODE-QUALITY-STANDARDS.md`, and
`.github/workflows/ci.yml` is the exact gate.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-targets --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
cargo audit --deny warnings
cargo deny --locked check
python3 scripts/check_doc_links.py
python3 scripts/check_readme_assets.py
python3 scripts/check_release_config.py
ruff check scripts
ruff format --check scripts
python3 -m unittest discover -s scripts -p "test_*.py"
```

CI additionally runs cross-target Clippy (macOS and Windows), third-party
license inventory comparison (`THIRD-PARTY-LICENSES.html`), 80 percent
whole-workspace and 90 percent trust-kernel line coverage (`cargo llvm-cov`),
native Windows, macOS, and Linux suites, PTY and recovery-identity fixtures,
and sharded `cargo-mutants` campaigns over `src/core/` and
`crates/noter-platform/`.

## Repository gates

- **Dependencies and network:** Search for an existing module or helper before
  adding one. New runtime dependencies need a rationale and must pass
  `deny.toml`; no network client crates. Update networking is explicit,
  release-only, and carries no document data or identifier.
- **No gate weakening:** No new `#[allow]`, Clippy allow, `.cargo/mutants.toml`
  exclusion, coverage ignore pattern, lowered threshold, removed assertion, or
  test weakened to accept wrong behavior without a narrow, commented, reviewed
  exception.
- **Evidence:** Every behavior change comes with the smallest test that fails
  without it. Byte fidelity needs golden or property tests; save, recovery, and
  conflict paths need failure-path assertions inside mutation scope. Input,
  untrusted terminal output, and byte-indexed code need multibyte, wide, and
  control-character tests. Performance claims need measurements (`benches/`,
  `scripts/run_m1_baseline.py`). UI changes need regenerated Light and Dark
  screenshots (`docs/DEVELOPMENT.md`). Filesystem, recovery, security, and
  release changes need native fixtures, evidence records, and independent
  fresh-context review before merge.
- **Generated files and state:** Keep `THIRD-PARTY-LICENSES.html`, `CHANGELOG.md`
  (under Unreleased), roadmap status, affected contracts, and ADRs current.
  Avoid placeholders, TODOs, dead code, and commented-out implementations.
- **Git and releases:** Keep one protected `main` branch and require exact-head
  CI before merge. Tagging, publishing, and version bumps follow
  `docs/RELEASING.md` and never happen as a side effect of other work.

## Deeper docs

- [docs/README.md](docs/README.md) (index to every document)
- [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) and [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/DESIGN.md](docs/DESIGN.md) and [docs/adr/README.md](docs/adr/README.md)
- [docs/CODE-QUALITY-STANDARDS.md](docs/CODE-QUALITY-STANDARDS.md)
- [docs/RELEASING.md](docs/RELEASING.md) and [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)
- [CHANGELOG.md](CHANGELOG.md)
