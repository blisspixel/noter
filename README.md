# Noter

[![CI](https://github.com/blisspixel/noter/actions/workflows/ci.yml/badge.svg)](https://github.com/blisspixel/noter/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/blisspixel/noter?include_prereleases)](https://github.com/blisspixel/noter/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

**A fast, private, native Notepad replacement for plain text and Markdown.**

Open any `.txt` or `.md` file and start writing: Markdown files render cleanly
in Markdown Mode while Text Mode and `noter --tui` keep source exact to the
byte, backed by verified atomic saves, BLAKE3 conflict checks, and
owner-restricted crash recovery. Built in compiled native Rust as one document
per window, with no AI, no accounts, no telemetry, and no WebView.

![Noter editing Markdown in the default Dark theme](docs/assets/noter-dark.png)

[Compare Light, Text Mode, and Green Screen](docs/THEMES.md#screenshots)
using the same file. Switching modes preserves every byte, line ending, BOM,
and normalization form. Noter also includes Amber Screen, Linux Omarchy
palette integration, and local color-only TOML themes.

## Why Noter

- **Data safety first:** Atomic sibling replacement, BLAKE3 external-change
  conflict detection, strict UTF-8 and mixed line-ending preservation, and
  private crash recovery scoped to one owner. Architecture in
  [docs/DESIGN.md](docs/DESIGN.md).
- **Text, Markdown, and Terminal parity:** Switch freely between exact Text
  Mode and source-backed Markdown Mode with CommonMark + GFM diagnostics,
  Myers SES diff previews, and semantic-verified Format Markdown, or run
  `noter --tui` with unified Unicode UAX #29 word counting and navigation across
  all views.
- **Privacy without caveats:** Zero telemetry, zero analytics, zero logging of
  document bytes, no remote asset fetches from Markdown, and no background
  network activity. Full guarantee in [docs/PRIVACY.md](docs/PRIVACY.md).
- **Native and quiet:** Compiles to a single native binary that sleeps when
  idle and resolves local system fonts on demand for global scripts. Currently
  supports interactive files up to 8 MiB in the window while the virtualized
  50 MiB editor gate advances in [#51](https://github.com/blisspixel/noter/issues/51).
- **Single-document focus:** No workspace trees, tabs, extension hosts, or
  proprietary file formats.

## Install and quick start

Until beta.2.6 is published, use the [beta.2.5 downloads](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.5) or build from source.
After publication, download a binary release for Windows, macOS, or Linux from
[v0.1.0-beta.2.6](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.6)
or install with the release script (inspect scripts before running, and back up
any existing Windows `noter.exe.old` file first if `noter.exe` is present; see
the [installation guide](docs/INSTALLATION.md#standalone-binary-install)):

Windows (PowerShell):

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.6/scripts/install.ps1 -OutFile install-noter.ps1
powershell -ExecutionPolicy Bypass -File .\install-noter.ps1 -Version 0.1.0-beta.2.6
```

macOS or Linux (`curl`, `tar`, `xz`, `sha256sum`/`shasum`):

```sh
curl -fsSLo install-noter.sh https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.6/scripts/install.sh
sh install-noter.sh --version 0.1.0-beta.2.6
```

To build from a local checkout, run `.\scripts\install.ps1` on Windows or
`sh scripts/install.sh` on macOS/Linux.

```sh
noter notes.md             # open in native window (Markdown Mode for .md)
noter --tui notes.txt      # edit directly in the terminal
noter theme list           # list built-in and local user themes
noter theme check FILE     # validate contrast and schema of a custom theme
noter update               # local status only
noter update --check       # explicitly check GitHub releases
```

In the terminal, press **F3** to review Markdown diagnostics or **F4** to
[preview formatting](docs/MARKDOWN.md#terminal-review). Escape cancels
either review.

Full install destinations, CLI reference, SHA-256 + GitHub attestation
verification, and clean uninstall steps live in
[docs/INSTALLATION.md](docs/INSTALLATION.md).

## Status and known issues

**Source version:** `0.1.0-beta.2.6`

Noter is in prerelease; keep backups of important files. Complete readiness
criteria, milestone exit evidence, and change history live in
[docs/RELEASE_READINESS.md](docs/RELEASE_READINESS.md),
[docs/ROADMAP.md](docs/ROADMAP.md), and [CHANGELOG.md](CHANGELOG.md).

Open platform and data-affecting limitations:

- **Right-to-left editing in the window
  ([#60](https://github.com/blisspixel/noter/issues/60),
  [#69](https://github.com/blisspixel/noter/issues/69)):** Under certain
  fallback fonts in `egui`, accessible text runs can duplicate characters and
  visible RTL caret hit-testing can diverge from the edited scalar. Undo
  reverses unintended edits.
- **Manual cleanup of retained save copies on Unix
  ([#59](https://github.com/blisspixel/noter/issues/59)):** On Linux and
  macOS, each in-place save keeps the displaced `.noter-save-*.tmp` copy for
  manual inspection and pauses after eight retained copies per destination until
  you delete unneeded files (Noter lists sanitized basenames with `Copy path`).
  Windows removes verified single-link siblings safely by open handle.

## Documentation

Complete documentation map in [docs/README.md](docs/README.md).

| Guide | Topics covered |
| --- | --- |
| [Installation & CLI](docs/INSTALLATION.md) | Binary installers, source builds, CLI flags, updates, and uninstall |
| [Native Markdown Mode](docs/MARKDOWN.md) | Source-backed Markdown editing, CommonMark/GFM diagnostics, and Format |
| [Themes & Screenshots](docs/THEMES.md) | Light, Dark, Green/Amber CRT screenshots, contrast rules, and custom TOML themes |
| [Privacy Contract](docs/PRIVACY.md) | Offline guarantees, zero telemetry, and private state bounds |
| [Technical Design](docs/DESIGN.md) | Trust kernel, save protocol, recovery ledger, M6 engine, and TUI |
| [Product Requirements](docs/REQUIREMENTS.md) | Functional contracts, resource budgets, platform baselines, and non-goals |
| [Roadmap](docs/ROADMAP.md) | Milestones, release train, verification gates, and exit criteria |
| [Release Readiness](docs/RELEASE_READINESS.md) | Automated CI coverage, native verification matrix, and deferred items |
| [Code Quality Standards](docs/CODE-QUALITY-STANDARDS.md) | Required checks, LCOV thresholds, and mutation testing policy |
| [Changelog](CHANGELOG.md) | Released versions and unreleased changes |
| [Contributing](CONTRIBUTING.md) | Working agreements and pull-request checks |
| [Security Policy](SECURITY.md) | Supported artifacts and vulnerability disclosure |

## License

Noter is licensed under the [Apache License 2.0](LICENSE).
