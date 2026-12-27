# Release Process

**Reviewed:** 2026-12-07

**Current status:** Noter publishes explicitly scoped prerelease builds for
careful dogfood. No supported stable binary release has been published. Running
a publication job requires an explicit release decision and evidence for the
applicable checkpoint.

## Release outputs

The pinned dist 0.32.0 configuration plans these outputs from one source
revision:

- `.tar.xz` archives for glibc Intel Linux, Intel macOS, and Apple Silicon macOS;
- a `.zip` archive and protected per-machine MSI package for Intel Windows;
- attested POSIX and PowerShell convenience installers;
- a Homebrew formula;
- SHA-256 files and one unified checksum list;
- a generated third-party dependency inventory and bundled-font license in
  every binary package;
- target-specific CycloneDX 1.5 SBOMs for all four release targets; and
- GitHub artifact attestations for every published archive, installer,
  checksum, manifest, formula, and SBOM.

The Intel Linux archive is built on Ubuntu 22.04. That image supplies glibc
2.35, which is the minimum for the published binary. Ubuntu 24.04 would raise
the floor to glibc 2.39. The release plan, global packaging, and host jobs
stay on Ubuntu 22.04 for the same reason.

The generated SHA-256 sidecars and unified checksum list cover the source
archive, platform archives, and Windows MSI. They do not cover the installer
scripts, Homebrew formula, SBOMs, or distribution manifest. The generated
PowerShell installer does not verify its downloaded archive, and the POSIX
installer can skip archive verification when `sha256sum` is unavailable. The
strongest prerelease installation path is therefore a manually downloaded archive
whose checksum and GitHub attestation were both verified before extraction.

Attestation establishes GitHub-hosted build provenance. It is not Windows or
macOS code signing. A release must disclose the signing state plainly and must
not describe unsigned artifacts as signed.

## Required release gate

The complete gate below applies to a release candidate or stable release. An
earlier explicitly scoped prerelease may publish only when the roadmap defines a narrower
checkpoint, a dedicated correctness matrix records every pass and limitation,
deferred rows are assigned to a later blocking milestone, and the release notes
state the backup, signing, and platform-evidence limits. No checkpoint may
defer a critical or high security or data-safety defect.

The 2026-10-11 beta.2 decision is such a scoped prerelease. Its required and
deferred native rows are listed in [RELEASE_READINESS.md](RELEASE_READINESS.md).
The 2026-10-12 beta.2.1 decision is the same class of checkpoint: it publishes
the retained-warning, volatile-recovery, and word-deletion follow-up without
claiming the beta.3 editor, continuous Markdown, or RC exits.
The 2026-10-13 beta.2.2 decision is the same class: it publishes the
retained-sibling bound and handle-checked removal. Unix still cannot delete
the verified object, so issue #59 stays open.
The 2026-12-07 beta.2.3 decision is the same class: it publishes the
`eframe` 0.38 / `skrifa` 0.50 / `rfd` 0.18 upgrade, per-file retained sibling
scoping, Windows split-ESC timing, status-bar word counts, the Dark-default
window themes overhaul and user theme files, and explicit user-initiated GitHub
release updates. This checkpoint does not claim the beta.3 editor, continuous
Markdown, or RC exits.
This exception changes feature sequencing and supported-environment claims;
it does not waive automated gates, artifact verification, independent review,
or a known security or data-safety defect. Deferred first-release matrix rows
remain blockers for beta.3 or RC as assigned there.

1. The version, lockfile, changelog, and release notes agree.
2. The candidate is the exact clean tip of the protected `main` branch.
3. Required CI, dependency audit, license policy, coverage, mutation, and
   documentation checks pass on that commit.
4. The complete manual platform matrix is recorded for supported Windows,
   macOS, X11, and Wayland environments.
5. Clean install, reinstall, upgrade, rollback, and uninstall checks pass as a
   standard user.
6. The complete README capture set is regenerated from the candidate and
   reviewed at 100 and 150 percent scale: Dark Markdown, Light Markdown,
   Light Text, and Green Screen Markdown.
7. Runtime inspection finds no unexpected network activity or sensitive logs.
8. No unresolved critical or high security or data-safety defect exists.
9. The release-candidate dogfood period and independent-user requirement in the
   roadmap are complete.

The first public artifact should remain a prerelease until the full M7 exit
criteria are met. The current workflow rejects stable version tags and accepts
only a matching prerelease version such as `0.1.0-alpha.2` committed in both
workspace packages.

Windows Installer compares only the first three numeric ProductVersion fields.
The MSI therefore uses an independent, strictly increasing three-field package
sequence while `ARPDisplayVersion` shows the exact Noter SemVer. Increment the
package sequence for every published MSI, never reuse it for a different build,
and update the validator expectation in the same reviewed change. This keeps
major upgrades and downgrade refusal deterministic without enabling ambiguous
same-version upgrades. cargo-wix reads `package.metadata.wix.version` when that
key is present and refuses a prerelease it cannot reduce to one integer. Keep
that override equal to the MSI ProductVersion. The Cargo package version and
ARPDisplayVersion remain the Noter SemVer.

## Local preflight

Run the normal repository gates first, then verify the reviewed distribution
configuration and plan with the exact pinned dist executable:

```text
python scripts/check_release_config.py
dist plan --tag v<VERSION>
```

The checked-in workflow and MSI definition intentionally harden cargo-dist's
generated templates. The validator replaces the generator's drift check: it
enforces least-privilege workflow tokens, immutable action and bootstrap-tool
pins, complete SBOM and attestation paths, permanent MSI identities, a protected
Program Files destination, and a byte-exact Apache-2.0 license sidecar. Do not
regenerate either file in place without reviewing and reapplying those controls.

The plan must include every intended target, both installer scripts, checksums,
the source archive, all four target-specific SBOMs, third-party notices, and
native Windows packaging. The SBOMs are cargo-dist extra artifacts generated by
the bounded repository script; built-in generic SBOM generation stays disabled
so the manifest cannot name a file that differs from the published set. Review
dependency duplication, dynamic linkage, package metadata, the reviewed release
notes, and every signing or platform-support warning.

The workflow treats `releases[0].artifacts` in the pinned cargo-dist plan as the
authoritative payload, while also requiring that list to equal Noter's reviewed
20-file archive, installer, checksum, formula, source, and SBOM inventory. Each
local target build and the repository-defined global build must succeed.
Workflow artifacts download into separate source directories; the bounded
repository validator rejects a missing or extra container, non-regular file,
unexpected manifest, size excess, or duplicate filename before it copies any
input into cargo-dist's shared directory. It binds every archive, checksum, and
SBOM to its expected target or global build, verifies each SHA-256 sidecar
against the corresponding artifact, and requires the unified checksum to match
that exact verified set.

The third-party notice is generated by
`python scripts/generate_third_party_licenses.py`. The bounded renderer consumes
frozen cargo-about JSON, validates every component mapping, and scans the legal
files packaged in each checksum-locked third-party source tree. It keeps declared
SPDX expressions separate from the union of license, copyright, and notice
texts, ignores absolute source paths, normalizes line endings, sorts every
component and relative source mapping, and rejects unsafe or unbounded input.
Discovery excludes conventional non-runtime trees and source-code lookalikes.
It recognizes compact third-party notice conventions and bundled font license
sidecars that do not use a generic license filename.
Legal-file reads reject links, Windows reparse points, hard links, directory
replacement, and observed concurrent mutation before contributing any text.
This distinction follows the Cargo manifest model for
[`license` and `license-file`](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields)
and SPDX guidance that copyright notices are not represented by short-form
[license identifiers](https://spdx.dev/learn/handling-license-info/#copyright-notices).
CI regenerates and byte-compares the result on Linux, with a fail-closed
diagnostic capped at 64 KiB.

The release validator binds the complete release workflow, CI workflow, WiX
authoring source, and cross-platform CI test job to reviewed SHA-256 digests in
addition to checking their semantics. Its CI invocation uses an explicit
isolated Python shell so inherited run defaults cannot suppress the validator.
Any intentional change requires a security review of the affected publication,
installation, or native-test path before updating the corresponding digest in
`scripts/check_release_config.py`.

## Hosted dry run

From the clean candidate commit, dispatch the `Release` workflow with the input
`dry-run`. That input builds and uploads temporary workflow artifacts but cannot
run the host, attestation, or GitHub Release jobs. The dry-run-only
`inspect-packages` jobs revalidate the complete payload on fresh target
runners. They check the archived binary version and theme validation,
invoke installer help offline, and test a clean Windows MSI install and
removal. Inspect every archive and installer from the completed run.
These smoke tests do not cover upgrades or interactive editing.

## Publication

Publication is intentionally separate from ordinary CI. After explicit release
approval, dispatch the `Release` workflow from the exact candidate commit with
the matching prerelease `v<VERSION>` input. After every platform and global
artifact job succeeds, the workflow refreshes protected `main`, requires the
dispatch commit to be its exact tip, verifies successful main-push CI for that
exact commit, and atomically creates or verifies the tag at that commit.
Cargo-dist prepares the merged hosting manifest. The workflow creates a private
draft release with the exact downloaded artifacts, then attests the same build
payload. A safe retry accepts only the same private prerelease draft, removes
its prior assets, and replaces them from the current exact workflow artifacts.
Before attestation, a fresh GitHub API readback must report exactly the same
asset names, sizes, uploaded states, and server-side SHA-256 digests as the
bounded local regular files. The workflow then refreshes `main` again,
revalidates the tag target, repeats the exact remote-asset readback immediately
before the publication call, installs the reviewed prerelease notes, publishes
the draft, and reads back its final prerelease state. No release becomes public
before exact-head CI, exact payload assembly, both remote upload ratifications,
attestation, and the final main-tip and tag checks succeed. The notes direct
users to download an artifact before executing it and verify GitHub attestation,
applicable checksums, and the exact-tag installation guide.

GitHub does not provide a release-publication operation that is atomically
conditional on the current `main` ref. The final refresh is therefore placed
directly beside the publication call, but a ref change can still race that API
boundary. Keep protected `main` frozen and do not manually change the draft or
its assets from the initial immutable-target check through the final
published-state readback. The immutable tag binding remains mandatory even
during that operational freeze and is never replaced by a branch-name hint.

SBOM generation treats only the three exact legacy slash-separated license
spellings present in upstream package metadata as named values. Cargo Deny and
the source-license inventory remain the enforcement and notice-preservation
gates for those dependencies.

Do not add a statically linked target such as musl until its non-Cargo runtime
components, license notices, linkage evidence, and SBOM representation are part
of the same validated release payload.

After publication, verify the tag target, release status, manifest, checksums,
SBOM, attestations, installer behavior, and version output from newly installed
artifacts. Record the release URL and evidence commit in the changelog and
roadmap. Keep failed artifacts private and preserve logs needed to diagnose a
failed publication.
