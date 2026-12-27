# Privacy Contract

**Effective for release candidates:** August 2026

**Status:** Product contract. A release is not privacy-verified until dependency
review and runtime network inspection pass on every supported platform.

Noter is designed for local text and Markdown. Document data has no reason to
leave the machine during editing.

## 1. No background network activity

The official Noter application has no telemetry, analytics, advertising,
account, synchronization, remote font, remote image, link preview, automatic
crash upload, or background update check.

Noter does not fetch Markdown assets or execute embedded content. An unexpected
background connection is a critical security defect.

## 2. Explicit external actions

A link opens outside Noter only after the user selects it. Opening
`Help > Check for Updates` or running `noter update` shows local status
without contacting GitHub. Pressing **Check for updates** in that dialog
or running `noter update --check` uses the system
`curl` to query the [GitHub releases API](https://api.github.com/repos/blisspixel/noter/releases?per_page=1).
The request identifies the client as `noter-updater`. Noter compares the
release version and chooses a compatible asset locally.

Confirming an installation or running `noter update --install` can also
download the selected archive and checksum from GitHub. The asset name
identifies the requested platform and architecture. As with any direct
download, the server can see the connection's IP address. Update requests
must never include document content, paths, search text, a stable installation
identifier, or analytics.

## 3. Files Noter may read

Noter reads document content only when:

- the user selects or explicitly launches that path;
- the user selects a recent-file entry created by an earlier explicit open; or
- Noter validates a versioned recovery record that Noter created.

Noter does not crawl document folders, index unrelated files, inspect
neighboring documents, or follow Markdown references to collect content. It
lists its own recovery directories, and it lists font directories as described
next.

When text contains characters the bundled fonts cannot draw, the window walks
the operating system's standard font directories and the user's own font
directories to a bounded depth, lists font files (`.ttf`, `.otf`, `.ttc`,
`.otc`), and reads candidate files in full, one at a time, until those
characters are covered. Fonts that cover them stay loaded for the session.
Noter records nothing about the fonts it finds, and the text that prompted the
search never leaves the process.

## 4. Local state

Preferences, window state, and recent-file paths belong in the platform's
per-user application directory. Recovery records belong in the private
per-user state directory, not a shared temporary directory.

Recovery and durable-save staging can contain complete document bytes. They
therefore require restrictive creation permissions, bounded size and retention,
checksums or identity validation where applicable, and explicit cleanup.
Recovery never silently overwrites the original document.

Current source refuses known volatile Linux tmpfs, ramfs and hugetlbfs state
roots before creating recovery entries. Existing files there remain untouched;
ordinary document editing and explicit saves remain available. This refusal
does not establish detection of every volatile backing device.

Unix staging files are created with mode 0600. macOS additionally suppresses ACL
inheritance during creation and verifies the finalized ACL before writing.
Windows explicitly assigns the process user's SID as owner and creates a
protected DACL granting full control only to that SID and SYSTEM, then verifies
the owner and exact DACL through the opened file handle before writing. A
filesystem that ignores or cannot report the policy is rejected and the
zero-byte file is removed through that same handle when supported.

When Unix replacement must retain a displaced original, Noter first validates
its identity, content, and metadata through the open object. An exact match is
restricted through that handle to mode 0600 before retention. macOS also removes
the ACL and verifies its absence. If validation or restriction fails, Noter
reports the retained artifact and does not claim that owner-only access was
established.

Each destination file may accumulate at most eight retained
`.noter-save-<tag>-<hex>.tmp` siblings tagged for its filename (plus any legacy
untagged `.noter-save-<hex>.tmp` siblings in that folder), so one note's
retained copies do not block saving other notes in the same directory. Another
save for that file refuses before creating a sibling, leaves the in-memory
document unreplaced, and does not delete by name. Save As to another directory
remains available. The window and the terminal can ask to remove the latest verified
single-link sibling. That action deletes the open handle only when the path
still names the same object and the object has one link. Unix cannot do that
deletion, so the file stays. [#59](https://github.com/blisspixel/noter/issues/59)
remains open for a Unix removal that is bound to the verified object.
Do not treat a filename pattern as proof that an artifact is safe to delete.

## 5. Diagnostics

Default diagnostics do not contain:

- document, clipboard, recovery, search, or replacement content;
- full document paths or recent-file lists; or
- user, machine, account, or installation identifiers.

Any future diagnostic export that needs sensitive context must be opt-in,
previewable, local by default, and separately specified before implementation.

## 6. No AI processing

Noter has no AI feature and does not transmit content for training, inference,
classification, moderation, or profiling.

## 7. Verification and reporting

Release evidence includes dependency-capability review, locked advisory checks,
build provenance, and runtime traffic inspection on Windows, macOS, X11, and
Wayland. Report unexpected file access, outgoing traffic, or sensitive log data
as a critical security issue.

### Linux ARM64 spot check (#153)

On 2026-12-26 at `576b669`, build with
`cargo build --locked --release --features screenshot-qa`. In a private
persistent temporary directory, trace the following commands separately
with `strace -f -e trace=%network`, including child processes. Keep trace
output private because it can include local paths and display data.

- `python scripts/check_tui_pty.py target/release/noter` passed without
  opening sockets.
- Under Xvfb with TCP disabled, software rendering and no Wayland display,
  `target/release/noter --theme dark --view markdown --screenshot "$TMPDIR/demo.png" docs/assets/noter-demo.md`
  opened two sockets, both local (`AF_UNIX`).

Neither run exercised the updater. This covers the terminal fixtures and
one X11 startup and render. It leaves interactive window flows, native
Wayland, Windows, macOS and continuous enforcement unverified.

### Automated Linux socket checks (#153)

The Linux test job runs [the socket check](../scripts/check_local_sockets.sh)
in a dedicated network namespace as an unprivileged user. The check first
requires the classifier to reject a child IPv4 socket and accept a Unix
socket. Neither control connects. It then traces socket creation by the PTY
suite, offline update status and a Markdown window under Xvfb, including
child processes. Only local Unix sockets are allowed. The job log records
counts. Raw traces stay in a private temporary directory until cleanup.

This detects new sockets on exercised paths. It cannot detect every use of
an inherited descriptor or activity delegated to a local service. It does
not install a startup filter or change update behavior. The dependency
gate separately bans selected network clients, servers, TLS libraries
and the egui inspection listener. Native traffic inspection remains required.
