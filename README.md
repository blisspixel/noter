# Noter

[![CI](https://github.com/blisspixel/noter/actions/workflows/ci.yml/badge.svg)](https://github.com/blisspixel/noter/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/blisspixel/noter?include_prereleases)](https://github.com/blisspixel/noter/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

**A private, native Notepad replacement for plain text and Markdown.**

Open any `.txt` or `.md` file and write: Markdown files open formatted in the
window while plain text and `noter --tui` stay exact to the byte, backed by
verified atomic saves and private crash recovery. Compiled native Rust, one
document per window, with no AI, no accounts, no telemetry, and no WebView.

| Dark (default) - Markdown Mode | Light - Markdown Mode |
| --- | --- |
| ![Noter editing Markdown in the default Dark theme](docs/assets/noter-dark.png) | ![Noter editing Markdown in the Light theme](docs/assets/noter-light.png) |
| **Light - Text Mode (exact source)** | **Green Screen (CRT) - Markdown Mode** |
| ![Noter showing exact Markdown source in Text Mode](docs/assets/noter-light-text.png) | ![Noter editing Markdown in the Green Screen CRT theme](docs/assets/noter-green-screen.png) |

Switching views never alters a single byte unless you edit. Noter opens in Dark
by default, supports paired Dark and Light slots, includes Amber Screen and
Linux Omarchy adaptation, and loads declarative local user themes; see
[docs/THEMES.md](docs/THEMES.md).

## Highlights

- **Private and local:** Zero telemetry, zero activity logging, no background
  network access, and no proprietary format. Full contract in
  [docs/PRIVACY.md](docs/PRIVACY.md).
- **Text, Markdown, and Terminal:** Switch between exact UTF-8 Text Mode and
  source-backed Markdown Mode (with portable diagnostics and
  semantic-preserving Format Markdown), or run `noter --tui` with modern and
  Nano shortcuts, mouse support, host terminal colors, and `NO_COLOR`.
- **Verified saves and private recovery:** Atomic replacement, BLAKE3 conflict
  checks, owner-restricted crash recovery, and live word counts in both status
  bars. Architecture in [docs/DESIGN.md](docs/DESIGN.md).
- **Native and quiet:** Compiled Rust that sleeps when idle and loads local
  system fonts on demand for any script. Currently edits files up to 8 MiB in
  the window; the virtualized 50 MiB editor is tracked in
  [#51](https://github.com/blisspixel/noter/issues/51).
- **One document, full focus:** Single-document ergonomics with no tabs, no
  sidebar workspace, and no platform creep.

## Install

Download [v0.1.0-beta.2.3](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.3)
for Windows, macOS, or Linux, or verify and install with the release script:

Windows (PowerShell):

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.3/scripts/install.ps1 -OutFile install-noter.ps1
powershell -ExecutionPolicy Bypass -File .\install-noter.ps1 -Version 0.1.0-beta.2.3
```

macOS or Linux (`curl`, `tar`, `xz`, `sha256sum`/`shasum`):

```sh
curl -fsSLo install-noter.sh https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.3/scripts/install.sh
sh install-noter.sh --version 0.1.0-beta.2.3
```

To build from source, clone the repository and run `.\scripts\install.ps1`
(Windows) or `sh scripts/install.sh` (macOS/Linux). Quick start:

```sh
noter notes.md           # open in the native window (Markdown Mode for .md)
noter --tui notes.txt    # edit in the terminal
noter theme list         # list built-in and local user themes
```

See [docs/INSTALLATION.md](docs/INSTALLATION.md) for install locations,
uninstallation, CLI options, updates, and `noter theme check FILE`.

## Status and known issues

**Source version:** `0.1.0-beta.2.3`

Noter is in prerelease; keep backups of important files. Current release
readiness, verification evidence, and milestone exit criteria live in
[docs/RELEASE_READINESS.md](docs/RELEASE_READINESS.md),
[docs/ROADMAP.md](docs/ROADMAP.md), and [CHANGELOG.md](CHANGELOG.md).

Open data-affecting issues:

- **Right-to-left editing in the window
  ([#60](https://github.com/blisspixel/noter/issues/60),
  [#69](https://github.com/blisspixel/noter/issues/69)):** Accessible text runs
  can duplicate characters under some fallback fonts, and visible RTL caret
  placement and hit testing can diverge from the edited character. Undo
  restores unintended edits.
- **Manual cleanup of retained save copies on Unix
  ([#59](https://github.com/blisspixel/noter/issues/59)):** On Linux and
  macOS, each in-place save keeps the displaced `.noter-save-*.tmp` copy for
  manual inspection and pauses after eight retained copies for that file until
  unneeded ones are removed. Windows deletes verified single-link siblings by
  handle.

## Documentation

Full index in [docs/README.md](docs/README.md).

| Document | Purpose |
| --- | --- |
| [Installation & CLI](docs/INSTALLATION.md) | Installers, source builds, CLI, and updates |
| [Native Markdown Mode](docs/MARKDOWN.md) | Source-backed Markdown editing, diagnostics, and formatting |
| [Themes](docs/THEMES.md) | Dark default, slots, contrast validator, and user theme files |
| [Privacy Contract](docs/PRIVACY.md) | Offline law, zero-telemetry guarantee, and local bounds |
| [Technical Design](docs/DESIGN.md) | Architecture, save protocol, recovery, and TUI |
| [Product Requirements](docs/REQUIREMENTS.md) | Functional contracts, budgets, and non-goals |
| [Roadmap](docs/ROADMAP.md) | Release milestones, version train, and exit criteria |
| [Release Readiness](docs/RELEASE_READINESS.md) | Automated, native, and deferred checkpoint gates |
| [Code Quality Standards](docs/CODE-QUALITY-STANDARDS.md) | CI gates, coverage, and mutation standards |
| [Changelog](CHANGELOG.md) | Version history and unreleased changes |
| [Contributing](CONTRIBUTING.md) | Working agreement and pull requests |
| [Security Policy](SECURITY.md) | Vulnerability disclosure |

## License

Noter is licensed under the [Apache License 2.0](LICENSE).
