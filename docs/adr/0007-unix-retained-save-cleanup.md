# ADR-0007: Unix retained save-sibling cleanup policy

**Status:** Proposed

**Date:** 2026-12-07

**Related issue:** [#59](https://github.com/blisspixel/noter/issues/59)

**Supersedes / extends:** [ADR-0003](0003-durable-replacement.md) (sections on Unix displaced-file retention and handle-bound deletion)

## Context

Under [ADR-0003](0003-durable-replacement.md), saving an existing file on Linux or macOS performs an atomic same-directory exchange (`renameat2(..., RENAME_EXCHANGE)` or `renamex_np(..., RENAME_SWAP)`), restricts the displaced previous version through its verified open descriptor to owner-only access (mode `0600`, zero-entry `no_inherit` ACL on macOS), and retains it as a `.noter-save-<16hex>-<32hex>.tmp` sibling.

Retaining that sibling is a deliberate fail-closed safety invariant:

- Portable Unix `unlinkat(dirfd, name, 0)` operates on a directory entry by name, not on an open file descriptor or inode identity.
- Between verifying a sibling's `(dev, ino, nlink, size, BLAKE3-256)` and calling `unlinkat`, another principal with write access to a shared containing directory could rebind `name` to a different file.
- The displaced file can also belong to a concurrent writer whose revision was exchanged out during commit.

However, live Linux playtesting recorded in [#59](https://github.com/blisspixel/noter/issues/59) exposed a major usability consequence of retaining every displaced version unconditionally on Unix:

1. Every routine save of an existing file on Linux and macOS emits a storage warning (`Wrote N bytes with 1 storage warning(s). ^R details.`), conditioning users to ignore storage warnings when real durability failures happen.
2. After eight saves of the same file (scoped per destination file since PR #120 / `#107`), further in-place saves pause until the user manually inspects and deletes hidden `.noter-save-*.tmp` siblings.
3. Windows already supports confirmed handle-bound deletion of a re-verified single-link retained sibling (`SetFileInformationByHandle` `FileDispositionInfoEx` / delete-on-close after opening without share-write/delete), whereas Unix currently offers no in-app removal action.

## Decision options

### Option A: Owner-only private parent verification before confirmed `unlinkat` (Recommended candidate for review)

Allow confirmed in-app deletion of a verified retained sibling on Unix **only** when every one of the following invariants holds on the held parent directory descriptor (`dirfd`) immediately before `unlinkat(dirfd, basename, 0)`:

1. **Parent ownership and non-shared write authority:** `fstat(dirfd)` proves the containing directory is owned by the process effective UID, has no group-write or other-write bits (`mode & 0o022 == 0`), and has no POSIX or NFSv4 ACL entry granting write, append, delete-child, or rename authority to any non-owner principal (analogous to [ADR-0004](0004-unix-recovery-namespace.md) for private recovery directories).
2. **Exact sibling re-verification via `openat(dirfd, basename, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)`:** Re-open the sibling relative to `dirfd` and prove it is still a regular file, matches the exact recorded `(dev, ino, size, BLAKE3-256)`, has `nlink == 1`, is owned by the process effective UID, and has mode `0600` (plus ACL absence on macOS).
3. **Explicit user confirmation or clean-predecessor policy:** Keep automatic deletion off by default until ratified; start with confirmed in-app removal (`x x` in TUI / confirmed button in GUI) bound to the typed receipt, and evaluate automatic cleanup of an uncontested same-content predecessor only after native multi-user testing proves zero cross-user race window.
4. **Fail closed in shared directories:** When the containing directory is group-writable, world-writable (even sticky, because another process owned by the same user is not the threat model while another user with write authority in a non-owner directory is), ACL-shared, or on a filesystem where ACL inspection is unsupported, refuse in-app `unlinkat` and keep the current manual inspection guidance.

**Trade-offs:**
- Closes the cross-user name-rebind window completely for private user directories (`0700` / `0755` owned by the user, which covers the vast majority of personal `~/Notes` and home folders).
- Does **not** close a same-UID hostile local process racing inside the user's own directory, which is already outside Noter's local threat model (a same-UID process already has full access to the note and editor memory).
- Preserves strict fail-closed refusal in shared project folders and `/tmp`.
- Still requires native Linux and macOS multi-user, ACL, and symlink/rebind tests before moving from Proposed to Accepted.

### Option B: Private per-user same-filesystem staging namespace

Move the displaced inode into a Noter-owned private directory on the same mount (mode `0700`, verified via ADR-0004 rules) using `renameat`, then unlink it inside that private directory.

**Trade-offs:**
- Requires discovering or creating a user-owned private directory on every arbitrary mount point where the user saves notes (e.g., external drives, secondary partitions, `/var`, project mounts), which frequently lacks root-level creation permissions and leaves visible hidden directories (`.noter-staging-<uid>`) at mount roots or parent directories.
- Adds significant mount-topology complexity without helping when the parent directory itself is shared and unprivileged users cannot create sibling directories there.

### Option C: Keep current fail-closed manual removal on Unix

Retain every displaced version on Unix, never call `unlinkat`, and keep the 8-sibling per-file pause with manual inspection guidance.

**Trade-offs:**
- Zero risk of removing a rebound path entry.
- Leaves every routine Unix save noisy with a storage warning and requires manual shell/file-manager cleanup every 8 saves per file.

## Consequences and gate before implementation

This ADR remains **Proposed** until the maintainer explicitly ratifies an option (Option A, B, or C) and records the scope update in [REQUIREMENTS.md](../REQUIREMENTS.md) and [ROADMAP.md](../ROADMAP.md). No Unix `unlinkat` path is enabled in `crates/noter-platform` while this ADR is Proposed.

If Option A is accepted, implementation must include:
- Native Linux and macOS tests proving refusal on group-writable, world-writable, sticky-shared, and ACL-writable parents.
- Native tests proving refusal when `(dev, ino)`, `nlink`, size, or BLAKE3-256 changes before removal.
- Explicit documentation of the remaining same-UID assumption in [PRIVACY.md](../PRIVACY.md) and [DESIGN.md](../DESIGN.md).
