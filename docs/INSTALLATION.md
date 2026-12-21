# Installation and Updates

**Reviewed:** 2026-12-17

**Guide version:** `0.1.0-beta.2.4`

The current [prerelease](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.4)
is beta.2.4. Its [publication record](evidence/beta2.4-publication-2026-12-08.md)
identifies the verified downloads and source commit. Changes in the
[Unreleased section](../CHANGELOG.md#unreleased) apply to the current
checkout only. Both builds report the same version until the next release.

Keep backups during evaluation. On Linux and macOS, each in-place save
retains the displaced previous version beside the destination. Saving
pauses after eight copies for that file until you inspect and remove
unneeded copies or choose Save As. See the [readiness record](RELEASE_READINESS.md)
for open recovery, editor and platform checks.

Windows and macOS artifacts lack platform signatures. Updates require an
explicit request. See the [release process](RELEASING.md).

## Prerelease artifacts

The artifacts are on the
[beta.2.4 release page](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.4).
Download an asset before executing it and verify its GitHub attestation.
Published SHA-256 sidecars and
the unified checksum list cover the source archive, platform archives, and
Windows MSI, but not installer scripts, the Homebrew formula, SBOMs, or the
distribution manifest. Manually download an
archive and verify both its checksum and attestation before extraction. Inspect
any installer script before use and never pipe a remote installer into a shell.
The Windows MSI is an unsigned per-machine evaluation package. It requires
elevation, installs under Program Files, and offers a system PATH entry; it is
not a supported stable installer.

## Standalone binary install

The commands below download the scripts from the beta.2.4 tag. Inspect
the downloaded script before running it. You can also build the checkout.

**Before updating on Windows**, close Noter and check the installation
directory. If both `noter.exe` and `noter.exe.old` exist, move the older
copy somewhere private first. The published beta.2.4 script and built-in
updater can delete an existing backup during replacement. Uninstall also
removes the retained executable.

Windows (PowerShell):

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.4/scripts/install.ps1 -OutFile install-noter.ps1
powershell -ExecutionPolicy Bypass -File .\install-noter.ps1 -Version 0.1.0-beta.2.4
```

macOS or Linux:

The binary installer needs `curl`, `tar`, and `xz` (`xz-utils` on Debian and
Ubuntu), plus `sha256sum` or `shasum` for checksum verification.

```sh
curl -fsSLo install-noter.sh https://raw.githubusercontent.com/blisspixel/noter/v0.1.0-beta.2.4/scripts/install.sh
sh install-noter.sh --version 0.1.0-beta.2.4
```

The binary installer:

1. finds the newest release, prereleases included, or the one named with
   `--version` (`-Version` on Windows);
2. picks the archive for the operating system and CPU architecture (x64 on
   Windows);
3. downloads the matching archive and its SHA-256 sidecar and verifies the
   checksum before extraction;
4. checks that the downloaded binary reports the expected version;
5. stages it beside the destination and renames it into place. On macOS and
   Linux, the stage has a private, exclusively created directory. The install
   location is
   `%LOCALAPPDATA%\Programs\Noter\bin` on Windows or `~/.local/bin` on macOS
   and Linux (`--root` / `-InstallRoot` chooses another root);
6. on Windows, adds that directory to the user `PATH`, keeping existing
   `%VARIABLE%` entries unexpanded; on macOS and Linux, prints a reminder when
   the directory is not on `PATH`.

On macOS and Linux, a binary install refuses a requested or resolved
destination with an ancestor owned by neither the installer nor root, writable
by other users, or bearing an unsupported access-control list. A link
inside a private directory may point to another private location. Choose a
location under your private home directory with `--root`. Even a private
folder under a shared writable `/tmp` fails this check. The tagged beta.2.4
script checks the directory after downloading. Its `--check` can succeed
for an unsafe destination.

On Windows, retrying the installer after an interrupted replacement restores
`noter.exe.old` if `noter.exe` is missing before another download or build.
Source installs build and verify a staged executable before replacing
the installed binary. A failed build or verification leaves the previous
executable in place.

`--uninstall` (`-Uninstall`) removes the binary, and on Windows its `PATH`
entry when the directory is otherwise empty. Documents, settings and recovery
records are untouched.

### Unreleased installer changes in the checkout

- On macOS and Linux, both source and binary installs check the nearest
  existing directory and its ancestors before building or downloading,
  then recheck at staging. A refusal names the directory to fix.
  `--check` prints the physical binary destination without creating folders.
  Linux also checks desktop entry and icon paths. Permission changes and
  a full disk can still prevent installation. Use `--binary` with a specific
  `--version` to preview a release without a network request.
- On Windows, the checkout installer and an updater built from this checkout
  refuse to overwrite an existing backup. If an update fails to restore the
  old version, inspect the reported backup path before making further changes.

The checksum sidecar comes from the same release as the archive, so it proves
the download arrived intact, not who built it. To verify provenance as well,
download the archive by hand and check its
[GitHub attestation](https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations/using-artifact-attestations-to-establish-provenance-for-builds)
with `gh attestation verify <archive> --repo blisspixel/noter` before
extracting it.

On Linux the window needs a few system libraries; see
[Linux window libraries](#linux-window-libraries).

## Source prerequisites

Install the following before using the source installer:

- [Git](https://git-scm.com/)
- [Rust through rustup](https://rustup.rs/)
- Windows, macOS, or Linux on a machine able to build a native Rust application

The repository pins Rust in `rust-toolchain.toml`. Rustup and Cargo may download
that toolchain and locked dependencies from their configured sources during the
first build.

## Source install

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

The source installer:

1. validates the local locked Cargo workspace;
2. builds into a private temporary Cargo root with the repository's pinned
   toolchain;
3. verifies the staged executable's version and command-line error contract;
   and
4. replaces an older Noter executable at the selected install root only after
   verification passes. By default, source installs target Cargo's bin
   directory (`~/.cargo/bin` on macOS and Linux, `%USERPROFILE%\.cargo\bin` on
   Windows, or `$CARGO_INSTALL_ROOT/bin`). On Linux, it also installs the
   desktop entry and icon to `~/.local/share/applications` and
   `~/.local/share/icons`.

Run from a checkout, the installer builds that source; pass `--binary`
(`-Binary`) to download a release instead. It does not fetch Noter source,
modify shell startup files, or request administrator access. It prints the
exact installed executable path when it finishes.

## Start and verify

Open a new terminal after the first Rust installation, then run:

```sh
noter --version
noter
```

Pass an existing document path to open it directly, for example
`noter README.md` from the repository checkout. Noter never creates that file
for you: a mistyped path fails on the command line instead of opening a window
that looks like a new blank document.

If `noter` is not found, use the exact path printed by the installer or add its
parent `bin` directory to `PATH`. A source install defaults to Cargo's per-user
binary directory, normally `%USERPROFILE%\.cargo\bin` on Windows and
`$HOME/.cargo/bin` on macOS and Linux; a binary install defaults to the
directories listed above.

Noter remains under active development. Keep backups and do not use it as the
only editor for important files until the release evidence in the roadmap is
complete.

### Linux window libraries

On Linux and the BSDs the window loads its keyboard, display, and OpenGL
libraries when it starts. Desktop installations normally have them. On a
minimal system, install:

| Distribution | X11 session | Wayland session |
| --- | --- | --- |
| Debian or Ubuntu | `libxkbcommon0 libxkbcommon-x11-0 libegl1` | `libxkbcommon0 libwayland-client0 libwayland-egl1 libegl1` |
| Fedora | `libxkbcommon libxkbcommon-x11 mesa-libEGL` | `libxkbcommon libwayland-client libwayland-egl mesa-libEGL` |
| Arch | `libxkbcommon libxkbcommon-x11 libglvnd` | `libxkbcommon wayland libglvnd` |

On X11, `libGL` (GLX) can stand in for `libEGL`. The session is Wayland when
`WAYLAND_DISPLAY` or `WAYLAND_SOCKET` is set.

If one is missing, Noter names it with these packages and exits with status 1 instead of opening
the window. The terminal interface (`noter --tui`) needs none of them.

### Linux file chooser portal and desktop integration

On Linux desktops, file Open and Save use the freedesktop file chooser portal or
`zenity`. On environments such as Hyprland where `xdg-desktop-portal-hyprland`
does not provide a `FileChooser` backend, install `xdg-desktop-portal-gtk` or
`zenity`. Noter probes the portal bus before opening a dialog and reports the
missing dependency instead of allowing the window to freeze.

The Linux installer (`scripts/install.sh`) also installs an XDG desktop entry
(`noter.desktop`) and SVG icon (`noter.svg`) under `$XDG_DATA_HOME`
(`~/.local/share`), with `StartupWMClass=noter` matching the window's
Wayland/X11 `app_id`.
Launcher and Open With requests pass the selected document to Noter, including
paths with spaces and Unicode characters. The executable's install path cannot
contain ASCII control characters or `=`; choose another install root if the
installer reports that restriction. Uninstall removes a marked launcher and
icon only when the launcher's command belongs to the selected install root,
preserving desktop files belonging to a different root.
Desktop setup runs after binary installation. A desktop-entry error can therefore
leave a verified binary installed; correct the reported XDG or install-root
configuration and rerun the installer to finish desktop integration.

## Command-line contract

```text
noter [OPTIONS] [--] [FILE]
noter update
```

| Invocation | Exit | Behavior |
| --- | --- | --- |
| `noter --version`, `noter -V` | 0 | Prints `noter <version>` and exits |
| `noter --help`, `noter -h`, `noter update --help` | 0 | Prints the usage block and exits |
| `noter` | runs, or 1 | Opens an untitled document in a window, or in the terminal interface on a headless Linux or BSD terminal. With no terminal and no reachable display, prints a short explanation and exits 1 |
| `noter FILE` | runs | Opens an existing readable file |
| `noter --tui [FILE]` | runs | Opens the document in interactive Terminal UI (TUI) mode |
| `noter --gui [FILE]` | runs, or 1 | Forces the desktop window. On Linux or BSD with no reachable display, prints the same short explanation and exits 1 |
| `noter update` | 0 or runs | Prints the local update status when no display is available or a named display cannot be reached, including when standard input is not a terminal. Otherwise opens it, titled `Update status - Noter` |
| Unknown option, invalid or missing option value, second document path | 2 | One error line on standard error, then a pointer to `noter --help` |
| A Linux or BSD window library cannot be loaded | 1 | The missing library and the packages that provide it |
| A Linux or BSD display is missing, or the named display cannot be opened | 1 | A short explanation and `noter --tui`. The terminal interface does not open by itself |
| FILE missing, a directory, or unreadable | 2 | `noter: cannot open ...` on one line; no help block |

`--theme system|light|dark|green|amber` selects the window's startup theme.
The terminal interface ignores it and uses the terminal's own colors. A
non-empty `NO_COLOR` turns terminal color off. `--view text|markdown` selects
the startup view for the window and the terminal. Their values are accepted
in any letter case. `--` ends option parsing so a document path may begin
with `-`.

Without `--gui` or `--tui`, Noter opens a window. On Linux, the BSDs, and other
non-macOS Unix systems, where windows need an X11 or Wayland display server, a
launch with none of `DISPLAY`, `WAYLAND_DISPLAY`, or `WAYLAND_SOCKET` set to a
non-empty value, and whose standard input and standard output are both
interactive terminals, opens the terminal interface instead, such as over SSH.
`noter update` prints the update status to standard output and exits 0 when no
display variable is set, whether or not standard input is a terminal, and when
a named display cannot be reached. A display that opens still shows the status
window. A normal launch with no display variable and no interactive terminal,
`--gui` with no display variable, or a named display that cannot be reached,
prints a short explanation and `noter --tui`, then exits 1. It does not open
the terminal interface.
macOS and Windows always open a window unless `--tui` is given. `--gui` and
`--tui` together are an argument error.

Argument mistakes fail on the command line. Problems with a file's *content*,
such as invalid UTF-8 or a document above the current interactive size limit,
open the window and report there, because those also reach Noter through the
Open dialog and desktop file associations rather than through a terminal.

The window title names the open document and marks unsaved changes with `*`. It
does not name the active view; the Mode control in the upper right of the window
shows and switches Text Mode and Markdown Mode.

An idle Noter window sleeps. It repaints on input, on the bounded external-change
check while focused, and when a dirty document is due to write its private
recovery copy.

## Update a source installation

Review and fast-forward the existing checkout, then rerun its installer.

Windows PowerShell:

```powershell
git pull --ff-only
.\scripts\install.ps1
```

macOS or Linux:

```sh
git pull --ff-only
sh scripts/install.sh
```

`--ff-only` refuses an implicit merge when local history has diverged. The
installer passes `--locked` and `--force` to Cargo in a private build root,
then verifies and replaces the executable at the selected install root.

## Installer options

| PowerShell | POSIX shell | Purpose |
| --- | --- | --- |
| `-Binary` | `--binary` | Download a release even when run from a checkout |
| `-FromSource` | `--from-source` | Build the checkout that contains the script |
| `-Source <path>` | `--source <path>` | Build a different local Noter checkout |
| `-Version <version>` | `--version <version>` | Download this release instead of the newest (binary installs only) |
| `-InstallRoot <path>` | `--root <path>` | Install into `<path>/bin` |
| `-Uninstall` | `--uninstall` | Remove the installed binary (and Linux desktop files) |
| `-Check` | `--check` | Validate the plan without installing |

Examples:

```powershell
.\scripts\install.ps1 -Check
.\scripts\install.ps1 -Binary -Version 0.1.0-beta.2.4
```

```sh
sh scripts/install.sh --check
sh scripts/install.sh --binary --version 0.1.0-beta.2.4
```

An explicit install root takes precedence, then `CARGO_INSTALL_ROOT` when set.
Otherwise a source build uses `CARGO_HOME` or Cargo's standard per-user
directory, and a binary install uses `%LOCALAPPDATA%\Programs\Noter` on
Windows or `~/.local` on macOS and Linux. The scripts pass the resulting
absolute path to the installer. Source builds pass a separate private temporary
root to Cargo, then copy the verified executable into the selected root so
repository or user configuration cannot silently redirect it. Only an x64
Windows build is published; Windows on ARM runs it through x64 emulation.

## Uninstall a source build

Run the installer from the checkout with its uninstall option:

```powershell
.\scripts\install.ps1 -Uninstall
```

```sh
sh scripts/install.sh --uninstall
```

For a custom installation, pass the same `-InstallRoot` or `--root` used to
install it. Source installs are managed by these scripts; Cargo builds in a
temporary root and has no new install record in the selected root. A Cargo
record from an older Noter source install may remain until removed separately.
Uninstall does not remove the Git checkout or Noter's per-user framework state.
The current build stores its
selected theme, Text Mode word-wrap preference, and editor zoom in `app.ron`
under the following directory:

| Platform | State directory |
| --- | --- |
| Windows | `%APPDATA%\Noter\data` |
| macOS | `~/Library/Application Support/Noter` |
| Linux | `$XDG_DATA_HOME/noter`, or `~/.local/share/noter` when unset |

Inspect that directory before deleting it.

Owner-restricted crash-recovery files use `recovery/records` for active instance
records and `recovery/quarantine` for damaged files. On macOS and Linux these
are under the state root above. Beta.2 on Windows writes new
recovery copies under `%LOCALAPPDATA%\Noter\recovery`, while preferences
remain under `%APPDATA%\Noter\data`. Startup also reviews an existing legacy
`%APPDATA%\Noter\data\recovery` root. Do not remove that old root until its
records have been explicitly restored or discarded.

Alpha.2 did not verify or bind the enclosing state and recovery directories.
Beta.2 implements the namespace checks described below, but recovery support
remains limited to a normally permissioned, local, owner-controlled per-user
directory. If the selected recovery root, `XDG_DATA_HOME`, or application-support
path is group-writable, ACL-shared, redirected, synchronized, network-hosted,
removable, or on a weak filesystem, recovery is unverified. Keep important work
saved and backed up, and do not rely on recovery from that state root.

Beta.2 on Windows validates the fixed NTFS directory chain,
rejects registered Cloud Files sync roots at the state or recovery directories,
reparse and cross-volume components,
retains its directory handles, rejects state ACLs with unprivileged mutation
rights, and hardens the recovery
subtree to a protected inheritable user-and-SYSTEM DACL before writing recovery
bytes. Record entry opens, creation, classification, new-record installation,
enumeration, and existing-record replacement use the retained directory
handles. Replacement preserves the old record in a private backup until the
new record is installed and both directory barriers succeed. A failed barrier
remains visible as a recovery persistence warning and leaves available records
for startup review. Quarantine directory barriers also use the held
directories. Other synchronization and redirection models are not yet
classified.
An old Roaming recovery record is restored by persisting a successor under
LocalAppData before deleting the old record. If the old recovery root exists
but cannot be verified, recovery is unavailable and its records remain in
place for later review.

Beta.2 on Linux and macOS binds the recovery namespace. If a
directory on the path to the state directory can be changed by another user,
the state directory is not yours, a recovery directory is a link, or the state
directory is on a known network file system, recovery is unavailable for the
session and the message names the directory and the reason; saves still work.
Noter makes its own state directory private when others can write it. Fix the
named directory's owner or permissions and restart Noter. On Linux you can
instead point `XDG_DATA_HOME` at a local directory you own; macOS always uses
`~/Library/Application Support/Noter`.

Beta.2.1 also refuses tmpfs, ramfs and hugetlbfs recovery
roots because they do not provide persistent storage. If a configured
`XDG_DATA_HOME` is memory-backed, choose a private directory on a persistent
local filesystem and restart. Existing records on the old root are preserved
but unavailable for startup review there; this change performs no migration
or deletion. Keep the original records until any deliberate transfer and
recovery have been verified. Ordinary document editing and explicit saves
remain available.

Uninstall and cleanup distinguish:

| Kind | Location | Safe to delete when |
| --- | --- | --- |
| Preferences | `app.ron` in the state directory above | You want default theme, wrap, and zoom |
| Recovery records | Windows: `%LOCALAPPDATA%\Noter\recovery`, plus any legacy `%APPDATA%\Noter\data\recovery`; macOS and Linux: `recovery/` under the state root | You have saved or discarded all unsaved work |

## Troubleshooting

### Cargo is not found

Install Rust through rustup, allow it to configure the Cargo binary directory,
open a new terminal, and rerun the installer.

### The pinned toolchain cannot be downloaded

Confirm that rustup can reach its configured distribution server, then run
`rustup show` in the checkout. The installer does not bypass the pinned
toolchain or substitute an unverified compiler.

### The install succeeds but `noter` is not found

Use the exact executable path printed at the end of installation. Add that
path's parent `bin` directory to `PATH` if the command should be available in
future terminals.

### A custom installation root behaves unexpectedly

Use the checkout installer with `-Check` or `--check`, then pass an explicit absolute
root. Use that same root for future updates and uninstallation.

## Current update actions

`Help > Check for Updates...` and `noter update` open the update dialog locally
without making any network request. Clicking **Check for updates** (or running
`noter update --check` from a terminal) sends one minimal HTTPS request to
GitHub Releases with no telemetry, cookies, document data, or installation
identifier, and displays the running version, latest release, and release notes
link.

Installing requires an explicit second confirmation (`Confirm install` in the
window, or `noter update --install` with a `y/N` confirmation prompt in the
terminal). Installation is blocked in the window while a document has unsaved
changes, and defers to Homebrew, the system package manager, or the Windows MSI
when running from a managed install location. Confirmed installs download the
matching archive and its `.sha256` sidecar over HTTPS TLS 1.2+, verify the
SHA-256 digest before extraction, and verify the staged binary's `--version`.
Unix replaces the executable by rename. Windows moves the previous executable
to a backup first and attempts to restore it if installation fails.
Any cancellation or verification failure
leaves the current installation unchanged. When a graphical display cannot open,
`noter update` (without `--check` or `--install`) prints the local update status
and exits without making any network request.

A session started by `noter update` names its window `Update status - Noter`
until the status is closed, so the command is not mistaken for a blank editor.
Closing the status returns the window to ordinary document titles.

This boundary avoids presenting a source checkout as a secure release channel.
Documentation will not recommend piping a script from a mutable branch into a
shell. A remote one-line installer becomes appropriate only after immutable,
versioned artifacts and authenticated release metadata exist.

## First-release contract

The first supported binary release must provide:

- portable archives for each supported operating-system and architecture pair;
- a PowerShell installer for Windows and a POSIX installer for macOS and Linux;
- an MSI or similarly native Windows package;
- a Homebrew formula for macOS;
- per-user installation without elevation by default;
- one release-manifest and artifact-verification policy shared by the GUI,
  command, and installers;
- safe reinstall, upgrade, rollback, and uninstall behavior; and
- clear disclosure when platform signing is unavailable.

Release bootstrap instructions must use a stable official endpoint, resolve an
immutable versioned artifact, verify authenticated metadata, and leave the
installer inspectable before execution.

## Update safety requirements

- Checks and downloads occur only after an explicit user action unless a later
  opt-in setting is separately designed and approved.
- Requests contain no document data, path, account, stable installation ID, or
  telemetry payload.
- The current and offered versions, release notes, size, and verification state
  are visible before replacement.
- An update cannot proceed while a document has unsaved changes.
- Downloads are bounded, staged privately, authenticated, and installed without
  damaging the working version on failure.
- Windows uses a separate verified updater process because a running executable
  cannot safely replace itself.
- Downgrades require an explicit version and confirmation.

## Release manifest

Every published release requires a machine-readable manifest containing:

- semantic version, channel, and source commit;
- supported operating-system and architecture tuples;
- exact artifact names, lengths, and SHA-256 digests;
- minimum supported operating-system versions;
- release notes and compatibility information; and
- signature and provenance references when available.

Installers fail closed on a missing asset, unsupported platform, malformed
manifest, incomplete download, digest mismatch, or unapproved downgrade. They
never fall back to building a mutable branch.

## Release verification matrix

Release evidence must cover clean install, reinstall, upgrade, downgrade,
rollback, and uninstall on Windows, Apple Silicon (`aarch64-apple-darwin`,
including M1-class hardware, intended baseline), Intel macOS
(`x86_64-apple-darwin`), X11, and Wayland. CI tests, docs, and macOS mutation
shards run on GitHub `macos-latest` ARM64 runners, while release workflows build
both `aarch64-apple-darwin` (`macos-15`) and `x86_64-apple-darwin`
(`macos-15-intel`). The minimum supported macOS OS version floor and physical
M1 hardware interactive qualification (VoiceOver, ProMotion/Retina scaling,
native APFS save and recovery, and clean install/uninstall) remain pending
until natively exercised. It must also cover paths with spaces and non-ASCII
characters, standard-user operation, interrupted and corrupted downloads, trust
failures, retained documents and settings, and recovery after installation
failure.
