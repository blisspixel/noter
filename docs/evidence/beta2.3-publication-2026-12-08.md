# Beta.2.3 Publication Verification

**Date:** 2026-12-08

**Published:** 2026-12-08 02:04:57 UTC. Public prerelease and artifact readback passed.

## Immutable release identity

- Release: [v0.1.0-beta.2.3](https://github.com/blisspixel/noter/releases/tag/v0.1.0-beta.2.3).
- Source and tag commit: `3b1666e37ff47cbb705ebd878493c270b498ba05`.
- Waves 1 through 5 (automation, `eframe` 0.38.0, per-file retained sibling scoping, missing-file CLI guidance, Windows timed TUI wait, Unicode word count, themes overhaul, explicit SHA-256 updater): [PR #120](https://github.com/blisspixel/noter/pull/120), squash-merged as `c34b735`.
- Version identity and refreshed Windows M5 baseline: [PR #121](https://github.com/blisspixel/noter/pull/121), squash-merged as `3b1666e`.
- Publication: [Release run 47960791373](https://github.com/blisspixel/noter/actions/runs/47960791373).
- Machine-readable asset record: [JSON receipt](beta2.3-publication-2026-12-08.json).

This is a scoped prerelease. It is not beta.3, not the completed continuous
Markdown workflow, and not the release candidate. The tag stays on `3b1666e`
after this later documentation commit.

## Automated gates

| Gate | Exact revision | Result |
| --- | --- | --- |
| [PR #120 CI 47924958936](https://github.com/blisspixel/noter/actions/runs/47924958936) | `5ad82b7` | Docs, formatting, three operating-system test jobs, coverage, and all 20 mutation shards passed |
| [PR #121 CI 47944049277](https://github.com/blisspixel/noter/actions/runs/47944049277) | `c7b3264` | Docs, formatting, three operating-system test jobs, coverage, and all 20 mutation shards passed |
| [Main-push CI 47955866869](https://github.com/blisspixel/noter/actions/runs/47955866869) | `3b1666e` | Every required job passed on protected `main` |
| [Dry run 47956735469](https://github.com/blisspixel/noter/actions/runs/47956735469) | `3b1666e` | Four target builds, including Windows MSI `0.0.7`, and global assembly passed; host skipped |
| [Publication 47960791373](https://github.com/blisspixel/noter/actions/runs/47960791373) | `3b1666e` | Plan, four target builds, global assembly, and host passed |

This publication closes issues
[#78](https://github.com/blisspixel/noter/issues/78),
[#83](https://github.com/blisspixel/noter/issues/83),
[#104](https://github.com/blisspixel/noter/issues/104),
[#107](https://github.com/blisspixel/noter/issues/107),
[#108](https://github.com/blisspixel/noter/issues/108),
[#109](https://github.com/blisspixel/noter/issues/109),
[#110](https://github.com/blisspixel/noter/issues/110),
[#111](https://github.com/blisspixel/noter/issues/111),
[#113](https://github.com/blisspixel/noter/issues/113),
[#114](https://github.com/blisspixel/noter/issues/114),
[#115](https://github.com/blisspixel/noter/issues/115),
[#116](https://github.com/blisspixel/noter/issues/116), and
[#117](https://github.com/blisspixel/noter/issues/117) (all merged in PR #120).
It does not close issues
[#44](https://github.com/blisspixel/noter/issues/44),
[#50](https://github.com/blisspixel/noter/issues/50),
[#51](https://github.com/blisspixel/noter/issues/51),
[#52](https://github.com/blisspixel/noter/issues/52),
[#53](https://github.com/blisspixel/noter/issues/53),
[#54](https://github.com/blisspixel/noter/issues/54),
[#59](https://github.com/blisspixel/noter/issues/59),
[#60](https://github.com/blisspixel/noter/issues/60),
[#69](https://github.com/blisspixel/noter/issues/69), or
[#112](https://github.com/blisspixel/noter/issues/112).

## Public package verification

Downloaded all 21 public assets. Every name, size, and GitHub SHA-256 digest
matched the local file. All six checksum sidecars and `sha256.sum` matched
those files. `dist-manifest.json` announces `v0.1.0-beta.2.3` and application
version `0.1.0-beta.2.3`.

All 21 GitHub attestations passed on the first attempt with the release
workflow, source digest `3b1666e37ff47cbb705ebd878493c270b498ba05`,
`refs/heads/main`, and hosted-runner policy enforced. Attestation is build
provenance. Windows and macOS artifacts are not platform-signed.

The four platform archives contain the README, changelog, license, third-party
notices, and Inter font license. The Windows archive executable reports
`noter 0.1.0-beta.2.3`, lists 7 built-in/theme rows via `noter theme list`,
confirms `Status: Already up to date.` via live `noter update --check` against
GitHub Releases, and has SHA-256
`89bb0319e6b9f17276e29f3aa050d1e2bea6cb086f5ec37c373b32bc98af8680`.
Read-only MSI inspection shows ProductVersion `0.0.7`, display version
`0.1.0-beta.2.3`, product name Noter, and upgrade code
`04EFB570-9D04-49E1-B908-F5CEBD979E1B`. Four CycloneDX 1.5 SBOMs identify
`0.1.0-beta.2.3`, with 180 Apple Silicon macOS, 181 Intel macOS, 168 Windows,
and 253 Linux dependency components.

```sh
gh release download v0.1.0-beta.2.3 --dir public-beta2.3
gh attestation verify PATH_TO_ASSET --repo blisspixel/noter --signer-workflow blisspixel/noter/.github/workflows/release.yml --source-digest 3b1666e37ff47cbb705ebd878493c270b498ba05 --source-ref refs/heads/main --deny-self-hosted-runners --format json
```

## Remaining gates

Issues #44, #50 through #54, #59, #60, #69, and #112 stay open. The native
Hyprland retest, the rest of the multi-user/power-loss recovery matrix, the
measured production editor gate (NVDA/VoiceOver/Orca/IME), full continuous
Markdown canvas, platform signing, clean-machine packaging matrix, and 14-day
RC dogfood are not verified by this tag.
