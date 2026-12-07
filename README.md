# Noter

[![CI](https://github.com/blisspixel/noter/actions/workflows/ci.yml/badge.svg)](https://github.com/blisspixel/noter/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/blisspixel/noter?include_prereleases)](https://github.com/blisspixel/noter/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

**Noter: a private, native Notepad replacement for plain text and Markdown.**

Open any `.txt` or `.md` file and write. Text and Markdown are both
first-class: in the window, Markdown files open with formatting while plain text
stays exact to the byte; the terminal edits both as exact text. Saves are
verified and crash recovery is private. Native Rust in a desktop window or your
terminal, one document per window with no tabs by design. No built-in AI
features, no account, no telemetry, no analytics, and no WebView.

Privacy comes first. Zero spyware, zero telemetry, zero activity logging, no
silent crash phone-home, and no background history of what you wrote or which
files you opened. Your files remain ordinary `.txt` and `.md` on disk, with no
proprietary cloud format or subscription vault. Local preferences such as theme,
wrap, and zoom stay ordinary settings on your machine.

## Highlights

- **Private and Local:** Compiled native Rust with no browser engine, no
  background network access, and no bundled AI. An idle window sleeps instead of
  draining battery on continuous repaints.
- **One File, Three Exact Views:**
  - **Text Mode:** UTF-8 byte fidelity, explicit line endings, and exact source
    inspection.
  - **Markdown Mode:** Editable source-backed blocks, formatting commands, and
    document-wide selection while leaving `.md` source untouched unless you edit
    it. Continuous editing, sticky formatting, and caret-aware delimiter reveal
    remain roadmap work.
  - **Terminal TUI Mode (`noter --tui`):** Lightweight terminal editing with
    modern and Nano shortcuts, mouse support, host terminal colors, and
    `NO_COLOR` support.
- **Verified Saves and Private Recovery:** Atomic file replacement, BLAKE3
  content hashing, sibling staging, verified permissions, and owner-restricted
  crash recovery. On Linux and macOS, each in-place save keeps the displaced
  previous version beside the destination and pauses after eight retained copies
  for that file until you inspect and remove unneeded ones.
- **Native and Responsive:** Native rendering, an idle window that sleeps
  instead of repainting, and a rope-backed document core. Today the window edits
  files up to 8 MiB; the measured latency budgets and virtualized 50 MiB editor
  remain roadmap work ([#51](https://github.com/blisspixel/noter/issues/51)).
- **Any Language:** Text in every script is preserved byte for byte. The window
  draws scripts beyond Latin, Greek, and Cyrillic with fonts already on your
  computer, loaded only when text needs them. The terminal interface measures
  wide and combining characters and relies on the terminal's own layout.
- **One Document, Full Focus:** Single-document ergonomics with no tabs, no
  sidebar workspace, and no platform creep. Word counts update live in both the
  window and terminal status bars.

The full privacy contract is in [docs/PRIVACY.md](docs/PRIVACY.md).

## Known issues

- **Right-to-left editing in the window
  ([#60](https://github.com/blisspixel/noter/issues/60),
  [#69](https://github.com/blisspixel/noter/issues/69)):** Under some fallback
  fonts, accessible text runs duplicate characters, and visible RTL caret
  placement and hit testing can diverge from the edited character even on a
  single-script line. Mixed left-to-right and right-to-left line reordering is
  also roadmap work. Use care when editing RTL text in the window; Undo restores
  an unintended edit.
- **Manual cleanup of retained save copies on Unix
  ([#59](https://github.com/blisspixel/noter/issues/59)):** Portable Unix APIs
  cannot bind deletion atomically to a verified open handle, so Linux and macOS
  keep displaced `.noter-save-*.tmp` copies for you to inspect and delete by
  hand rather than unlinking by name. Windows removes verified single-link
  siblings by handle.

## Interface

### One file, two views

These captures show the identical local file in Text Mode and Markdown Mode.
The source bytes do not change when the view changes.

| Text Mode | Markdown Mode |
| --- | --- |
| ![Noter showing the exact Markdown source in Text Mode](docs/assets/noter-light-text.png) | ![Noter showing the same file as editable structure in Markdown Mode](docs/assets/noter-light.png) |

### Light, dark, and CRT window themes

Each theme uses the same native text shaping, source-backed Markdown editor, and
deterministic demo file. Green Screen and Amber Screen are complete CRT phosphor
themes, not simple filters over a generic dark capture. Under the System theme
on Linux, Noter also adapts to session text scale and Omarchy palettes.

| Dark | Green Screen | Amber Screen |
| --- | --- | --- |
| ![Noter editing Markdown in the Dark theme](docs/assets/noter-dark.png) | ![Noter editing Markdown in the Green Screen theme](docs/assets/noter-green-screen.png) | ![Noter editing Markdown in the Amber Screen theme](docs/assets/noter-amber-screen.png) |

## Install

### Install a release

[Download beta.2.2](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.2)
for Windows, Linux, and macOS (Intel and Apple Silicon). These commands select
that release; you can also build from source below.
The installer verifies the archive's SHA-256 checksum and installs `noter` for
your user. Download it, read it, then run it:

Windows (PowerShell):

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.2/scripts/install.ps1 -OutFile install-noter.ps1
powershell -ExecutionPolicy Bypass -File .\install-noter.ps1 -Version 0.1.0-beta.2.2
```

macOS or Linux:

The binary installer needs `curl`, `tar`, and `xz` (`xz-utils` on Debian and
Ubuntu), plus `sha256sum` or `shasum` for checksum verification.

```sh
curl -fsSLo install-noter.sh https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.2/scripts/install.sh
sh install-noter.sh --version 0.1.0-beta.2.2
```

It installs to `%LOCALAPPDATA%\Programs\Noter\bin` (added to your user
`PATH`) on Windows and `~/.local/bin` on macOS and Linux. On Linux, it also
installs a desktop entry and icon for system application launchers. `--version`
(`-Version`) picks a release and `--uninstall` (`-Uninstall`) removes it; see
[docs/INSTALLATION.md](docs/INSTALLATION.md).

### Source install

You can also build the locked source checkout with the pinned Rust toolchain:

Windows PowerShell:

```powershell
git clone https://github.com/blisspixel/noter.git
cd noter
.\scripts\install.ps1
```

macOS or Linux:

```sh
git clone https://github.com/blisspixel/noter.git
cd noter
sh scripts/install.sh
```

A source install builds from the local checkout and installs to Cargo's bin
directory (`~/.cargo/bin` on macOS and Linux, `%USERPROFILE%\.cargo\bin` on
Windows, or `$CARGO_INSTALL_ROOT/bin`). On Linux, it also installs the desktop
entry and icon so Noter appears in system application launchers and "Open With"
menus.

Start Noter with `noter [FILE]`, or launch the terminal interface with
`noter --tui [FILE]`. Check version with `noter --version`. Full command-line
and update contracts are documented in [docs/INSTALLATION.md](docs/INSTALLATION.md).

## Project status

**Source version:** `0.1.0-beta.2.2`

[Beta.2.2](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.2),
published on 2026-10-13, is a scoped follow-up to the published
[beta.2.1](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.1)
prerelease. Its
[publication record](docs/evidence/beta2.2-publication-2026-10-13.md) identifies
that tag. It bounds retained save siblings and removes one only after a
fresh identity and single-link check. Unix keeps that file. It does not finish
the recovery matrix, the measured editor gate, or continuous Markdown editing.
Issues
[#44](https://github.com/blisspixel/noter/issues/44),
[#50](https://github.com/blisspixel/noter/issues/50),
[#51](https://github.com/blisspixel/noter/issues/51),
[#52](https://github.com/blisspixel/noter/issues/52),
[#53](https://github.com/blisspixel/noter/issues/53),
[#54](https://github.com/blisspixel/noter/issues/54),
[#59](https://github.com/blisspixel/noter/issues/59), and
[#60](https://github.com/blisspixel/noter/issues/60)
stay open. Keep backups during prerelease use.

Beta.2, published on 2026-10-11, fixed beta.1's terminal save-failure,
recovery, and terminal-control defects. Its
[publication record](docs/evidence/beta2-publication-2026-10-11.md) identifies
that release. Both interfaces share save safety, crash recovery, and bounded
Undo. Beta.2 also adds Linux desktop integration and mitigates hidden-window
Wayland stalls. Native Hyprland retesting remains pending. Confirmed removal of
retained save siblings, the virtualized large-file editor (M5), continuous
Markdown editing (M6), and platform signing and complete distribution evidence
(M7) remain open. The
[release readiness record](docs/RELEASE_READINESS.md) separates implementation,
automated evidence, native checks, and deferred checkpoint gates.

The privacy stance above is product law for every release, including alpha. What
is still unfinished is reliability, completeness, and packaging, not a planned
telemetry path. The [roadmap](docs/ROADMAP.md) defines the ordered path through
correctness alpha, beta, release candidate, and the first public-quality `0.1.0`.

## Documentation

Detailed architecture specifications, functional contracts, and evidence records
are maintained in the `docs/` index:

| Document | Purpose |
| --- | --- |
| [Roadmap](docs/ROADMAP.md) | Release milestones, version train, and exit criteria |
| [Technical Design](docs/DESIGN.md) | System architecture, state reducers, virtualized editor, and TUI |
| [Product Requirements](docs/REQUIREMENTS.md) | Functional contracts, performance budgets, and non-goals |
| [Installation & Updates](docs/INSTALLATION.md) | Binary installers, package management, and updater contracts |
| [Native Markdown Mode](docs/MARKDOWN.md) | Continuous editing, sticky formatting, and CommonMark conformance |
| [Privacy Contract](docs/PRIVACY.md) | Offline law, zero-telemetry guarantee, and local state bounds |
| [Code Quality Standards](docs/CODE-QUALITY-STANDARDS.md) | Merge gates, testing standards, and mutation coverage rules |
| [Changelog](CHANGELOG.md) | User-visible releases and version history |
| [Contributing](CONTRIBUTING.md) | Working agreement, development rules, and pull requests |
| [Security Policy](SECURITY.md) | Vulnerability disclosure and security contacts |

## License

Noter is licensed under the [Apache License 2.0](LICENSE).
